//! Lossless XML editing for configuration files.
//!
//! The edit helpers change only the selected XML attributes or elements and
//! leave all unrelated markup, comments, legacy class names and formatting in
//! place. Placement locations keep the units saved in the file; coordinate
//! edits use those units unless [`LocationEdit::units`] changes them.
//!
//! Missing optional catalogs are handled per operation:
//! - adding a reference creates a new catalog with the standard root element
//!   when `boards.xml` or `panels.xml` does not exist;
//! - removing a reference from a missing catalog returns an error.

use std::collections::HashSet;
use std::fs;
use std::io::Write as _;
use std::ops::Range;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use roxmltree::{Document, Node};

use crate::geometry::Side;
use crate::model::{Board, ErrorHandling, LengthUnit, Panel};
use crate::xml::{self, Element};

/// A unit-aware placement location edit.
///
/// `x`, `y`, `z` and `rotation` use the units saved on the placement's
/// `<location>` element. When a new location element is created, it uses
/// `units` when supplied, otherwise `Millimeters`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocationEdit {
    pub units: Option<LengthUnit>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
    pub rotation: Option<f64>,
}

impl LocationEdit {
    fn is_empty(&self) -> bool {
        self.units.is_none()
            && self.x.is_none()
            && self.y.is_none()
            && self.z.is_none()
            && self.rotation.is_none()
    }

    fn validate(&self) -> Result<()> {
        for (name, value) in [
            ("x", self.x),
            ("y", self.y),
            ("z", self.z),
            ("rotation", self.rotation),
        ] {
            if let Some(value) = value {
                ensure!(value.is_finite(), "location {name} must be finite");
            }
        }
        Ok(())
    }
}

/// Edits for one placement or legacy fiducial entry, selected by ID and side.
///
/// `None` leaves a field unchanged. For `part_id`, `comments` and
/// `PlacementHolderEdit::name`, the inner `None` clears the value and
/// `Some(value)` sets it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacementEdit {
    pub id: String,
    pub side: Side,
    pub enabled: Option<bool>,
    pub part_id: Option<Option<String>>,
    pub rank: Option<i32>,
    pub comments: Option<Option<String>>,
    pub error_handling: Option<ErrorHandling>,
    pub location: Option<LocationEdit>,
}

impl PlacementEdit {
    pub fn new(id: impl Into<String>, side: Side) -> Self {
        Self {
            id: id.into(),
            side,
            ..Self::default()
        }
    }
}

/// Edits for a board or panel root and its placements.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacementHolderEdit {
    pub name: Option<Option<String>>,
    pub dimensions: Option<LocationEdit>,
    pub placements: Vec<PlacementEdit>,
}

/// Update a legacy-compatible `<openpnp-board>` document.
pub fn update_board_xml(source: &str, edit: &PlacementHolderEdit) -> Result<String> {
    let updated = update_holder_xml(source, edit, HolderKind::Board)?;
    Board::from_xml(&updated).context("validating edited board XML")?;
    Ok(updated)
}

/// Update a legacy-compatible `<openpnp-panel>` document.
pub fn update_panel_xml(source: &str, edit: &PlacementHolderEdit) -> Result<String> {
    let updated = update_holder_xml(source, edit, HolderKind::Panel)?;
    Panel::from_xml(&updated).context("validating edited panel XML")?;
    Ok(updated)
}

/// Add a `<board>` reference to the contents of `boards.xml`, preserving all
/// other markup. A missing catalog file is not handled here; use
/// [`add_board_reference`] for the file-level operation.
pub fn add_board_reference_xml(source: &str, reference: &str) -> Result<String> {
    edit_catalog_xml(
        source,
        "boards.xml",
        "openpnp-boards",
        "board",
        CatalogAction::Add(reference),
    )
}

/// Remove a `<board>` reference from the contents of `boards.xml`.
pub fn remove_board_reference_xml(source: &str, reference: &str) -> Result<String> {
    edit_catalog_xml(
        source,
        "boards.xml",
        "openpnp-boards",
        "board",
        CatalogAction::Remove(reference),
    )
}

/// Add a `<panel>` reference to the contents of `panels.xml`.
pub fn add_panel_reference_xml(source: &str, reference: &str) -> Result<String> {
    edit_catalog_xml(
        source,
        "panels.xml",
        "openpnp-panels",
        "panel",
        CatalogAction::Add(reference),
    )
}

/// Remove a `<panel>` reference from the contents of `panels.xml`.
pub fn remove_panel_reference_xml(source: &str, reference: &str) -> Result<String> {
    edit_catalog_xml(
        source,
        "panels.xml",
        "openpnp-panels",
        "panel",
        CatalogAction::Remove(reference),
    )
}

/// Atomically replace or create an XML file after validating its syntax.
pub fn write_configuration_xml(path: impl AsRef<Path>, content: &str) -> Result<()> {
    let path = path.as_ref();
    Document::parse(content).context("validating configuration XML")?;
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::Builder::new()
        .prefix(".openpnp-config-")
        .tempfile_in(directory)
        .with_context(|| format!("creating temporary file in {}", directory.display()))?;
    temp.write_all(content.as_bytes())
        .with_context(|| format!("writing {}", path.display()))?;
    temp.as_file()
        .sync_all()
        .with_context(|| format!("syncing {}", path.display()))?;
    temp.persist(path)
        .with_context(|| format!("saving {}", path.display()))?;
    Ok(())
}

/// Read a board file, apply lossless edits and save the result atomically.
/// The output path may be the source path or a new file.
pub fn update_board_file(
    source: impl AsRef<Path>,
    output: impl AsRef<Path>,
    edit: &PlacementHolderEdit,
) -> Result<()> {
    update_holder_file(source.as_ref(), output.as_ref(), edit, HolderKind::Board)
}

/// Read a panel file, apply lossless edits and save the result atomically.
pub fn update_panel_file(
    source: impl AsRef<Path>,
    output: impl AsRef<Path>,
    edit: &PlacementHolderEdit,
) -> Result<()> {
    update_holder_file(source.as_ref(), output.as_ref(), edit, HolderKind::Panel)
}

/// Add a board reference to a `boards.xml` file. If the file does not exist,
/// a new catalog with the standard root element is created.
pub fn add_board_reference(catalog: impl AsRef<Path>, reference: &str) -> Result<()> {
    add_catalog_reference(
        catalog.as_ref(),
        "boards.xml",
        "openpnp-boards",
        "board",
        reference,
    )
}

/// Remove a board reference from an existing `boards.xml` file.
pub fn remove_board_reference(catalog: impl AsRef<Path>, reference: &str) -> Result<()> {
    remove_catalog_reference(
        catalog.as_ref(),
        "boards.xml",
        "openpnp-boards",
        "board",
        reference,
    )
}

/// Add a panel reference to a `panels.xml` file. If the file does not exist,
/// a new catalog with the standard root element is created.
pub fn add_panel_reference(catalog: impl AsRef<Path>, reference: &str) -> Result<()> {
    add_catalog_reference(
        catalog.as_ref(),
        "panels.xml",
        "openpnp-panels",
        "panel",
        reference,
    )
}

/// Remove a panel reference from an existing `panels.xml` file.
pub fn remove_panel_reference(catalog: impl AsRef<Path>, reference: &str) -> Result<()> {
    remove_catalog_reference(
        catalog.as_ref(),
        "panels.xml",
        "openpnp-panels",
        "panel",
        reference,
    )
}

#[derive(Clone, Copy)]
enum HolderKind {
    Board,
    Panel,
}

impl HolderKind {
    fn root_name(self) -> &'static str {
        match self {
            Self::Board => "openpnp-board",
            Self::Panel => "openpnp-panel",
        }
    }
}

fn update_holder_xml(source: &str, edit: &PlacementHolderEdit, kind: HolderKind) -> Result<String> {
    // Validate the input model first so unknown or malformed placement
    // selectors are rejected before XML ranges are touched.
    match kind {
        HolderKind::Board => {
            Board::from_xml(source).context("reading source board XML")?;
        }
        HolderKind::Panel => {
            Panel::from_xml(source).context("reading source panel XML")?;
        }
    }
    let doc = Document::parse(source).context("parsing source XML")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name(kind.root_name()),
        "expected <{}>, found <{}>",
        kind.root_name(),
        root.tag_name().name()
    );

    let mut edits = Vec::new();
    apply_holder_properties(source, root, edit, &mut edits)?;

    let mut selectors = HashSet::new();
    let entries = placement_entries(root);
    for placement_edit in &edit.placements {
        ensure!(
            !placement_edit.id.is_empty(),
            "placement edit requires an ID"
        );
        ensure!(
            selectors.insert((placement_edit.id.clone(), placement_edit.side)),
            "duplicate placement selector {:?} on {:?}",
            placement_edit.id,
            placement_edit.side
        );
        let matching = entries
            .iter()
            .copied()
            .filter(|entry| {
                entry.attribute("id") == Some(placement_edit.id.as_str())
                    && xml::side(*entry).ok() == Some(placement_edit.side)
            })
            .collect::<Vec<_>>();
        let entry = match matching.as_slice() {
            [] => bail!(
                "unknown placement {:?} on {:?}",
                placement_edit.id,
                placement_edit.side
            ),
            [entry] => *entry,
            _ => bail!(
                "ambiguous placement {:?} on {:?}",
                placement_edit.id,
                placement_edit.side
            ),
        };
        apply_placement_edit(source, entry, placement_edit, &mut edits)?;
    }

    apply_edits(source, edits)
}

fn placement_entries<'a, 'input>(root: Element<'a, 'input>) -> Vec<Element<'a, 'input>> {
    let mut entries = Vec::new();
    for list in root.children().filter(|node| {
        node.is_element() && (node.has_tag_name("placements") || node.has_tag_name("fiducials"))
    }) {
        let fiducials = list.has_tag_name("fiducials");
        for entry in list.children().filter(Node::is_element) {
            if entry.has_tag_name("placement") || (fiducials && entry.has_tag_name("fiducial")) {
                entries.push(entry);
            }
        }
    }
    entries
}

fn apply_holder_properties(
    source: &str,
    root: Element<'_, '_>,
    edit: &PlacementHolderEdit,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if let Some(name) = &edit.name {
        update_attribute(source, root, "name", name.as_deref(), edits)?;
    }
    if let Some(dimensions) = &edit.dimensions {
        dimensions.validate()?;
        let existing = root.children().find(|node| node.has_tag_name("dimensions"));
        match existing {
            Some(node) => update_location_element(source, node, dimensions, edits)?,
            None => append_children(
                source,
                root,
                vec![new_location_element("dimensions", dimensions)?],
                edits,
            )?,
        }
    }
    Ok(())
}

fn apply_placement_edit(
    source: &str,
    entry: Element<'_, '_>,
    edit: &PlacementEdit,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if let Some(enabled) = edit.enabled {
        update_attribute(
            source,
            entry,
            "enabled",
            Some(if enabled { "true" } else { "false" }),
            edits,
        )?;
        // Java normalizes legacy Ignore entries to a disabled Placement. If
        // the user explicitly edits enabled, also normalize the legacy type so
        // the changed state survives a reload through the model parser.
        if entry.attribute("type") == Some("Ignore") {
            update_attribute(source, entry, "type", Some("Placement"), edits)?;
        }
    }
    if let Some(part_id) = &edit.part_id {
        update_attribute(source, entry, "part-id", part_id.as_deref(), edits)?;
    }
    if let Some(rank) = edit.rank {
        update_attribute(source, entry, "rank", Some(&rank.to_string()), edits)?;
    }

    let mut appended = Vec::new();
    if let Some(comments) = &edit.comments {
        match comments {
            Some(comments) => {
                let markup = format!("<comments>{}</comments>", escape_xml_text(comments)?);
                if let Some(existing) = entry.children().find(|node| node.has_tag_name("comments"))
                {
                    replace_range(existing.range(), markup, edits);
                } else {
                    appended.push(markup);
                }
            }
            None => {
                if let Some(existing) = entry.children().find(|node| node.has_tag_name("comments"))
                {
                    replace_range(existing.range(), String::new(), edits);
                }
            }
        }
    }
    if let Some(handling) = edit.error_handling {
        let value = match handling {
            ErrorHandling::Default => "Default",
            ErrorHandling::Alert => "Alert",
            ErrorHandling::Defer => "Defer",
        };
        let markup = format!("<error-handling>{value}</error-handling>");
        if let Some(existing) = entry
            .children()
            .find(|node| node.has_tag_name("error-handling"))
        {
            replace_range(existing.range(), markup, edits);
        } else {
            appended.push(markup);
        }
    }
    if let Some(location) = &edit.location {
        location.validate()?;
        if !location.is_empty() {
            match entry.children().find(|node| node.has_tag_name("location")) {
                Some(node) => update_location_element(source, node, location, edits)?,
                None => appended.push(new_location_element("location", location)?),
            }
        }
    }
    if !appended.is_empty() {
        append_children(source, entry, appended, edits)?;
    }
    Ok(())
}

fn update_location_element(
    source: &str,
    node: Element<'_, '_>,
    location: &LocationEdit,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    location.validate()?;
    if let Some(units) = location.units {
        update_attribute(source, node, "units", Some(units_name(units)), edits)?;
    }
    for (name, value) in [
        ("x", location.x),
        ("y", location.y),
        ("z", location.z),
        ("rotation", location.rotation),
    ] {
        if let Some(value) = value {
            update_attribute(source, node, name, Some(&format_number(value)), edits)?;
        }
    }
    Ok(())
}

fn new_location_element(name: &str, location: &LocationEdit) -> Result<String> {
    location.validate()?;
    let mut markup = format!(
        "<{name} units=\"{}\"",
        units_name(location.units.unwrap_or(LengthUnit::Millimeters))
    );
    for (attribute, value) in [
        ("x", location.x),
        ("y", location.y),
        ("z", location.z),
        ("rotation", location.rotation),
    ] {
        if let Some(value) = value {
            markup.push_str(&format!(" {attribute}=\"{}\"", format_number(value)));
        }
    }
    markup.push_str("/>");
    Ok(markup)
}

fn format_number(value: f64) -> String {
    if value == 0.0 {
        "0.0".to_owned()
    } else {
        value.to_string()
    }
}

fn units_name(units: LengthUnit) -> &'static str {
    match units {
        LengthUnit::Meters => "Meters",
        LengthUnit::Centimeters => "Centimeters",
        LengthUnit::Millimeters => "Millimeters",
        LengthUnit::Feet => "Feet",
        LengthUnit::Inches => "Inches",
        LengthUnit::Mils => "Mils",
        LengthUnit::Microns => "Microns",
    }
}

/// Update or clear an attribute on `node`.
///
/// `Some(value)` sets the attribute and `None` removes it. A change that
/// leaves the file unchanged emits no edit.
fn update_attribute(
    source: &str,
    node: Element<'_, '_>,
    name: &str,
    value: Option<&str>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    match (node.attribute_node(name), value) {
        (Some(attribute), Some(value)) => {
            let escaped = escape_xml_attribute(value)?;
            if attribute.value() != value {
                edits.push(Edit {
                    range: attribute.range_value(),
                    replacement: escaped,
                });
            }
        }
        (Some(attribute), None) => {
            let mut range = attribute.range();
            let bytes = source.as_bytes();
            while range.start > node.range().start
                && matches!(bytes[range.start - 1], b' ' | b'\t' | b'\r' | b'\n')
            {
                range.start -= 1;
            }
            edits.push(Edit {
                range,
                replacement: String::new(),
            });
        }
        (None, Some(value)) => {
            let escaped = escape_xml_attribute(value)?;
            let inserted = format!(" {name}=\"{escaped}\"");
            let start = node.range().start;
            let tag = format!("<{}", node.tag_name().name());
            ensure!(
                source[start..].starts_with(&tag),
                "unsupported qualified XML tag <{}>",
                node.tag_name().name()
            );
            let position = start + tag.len();
            edits.push(Edit {
                range: position..position,
                replacement: inserted,
            });
        }
        (None, None) => {}
    }
    Ok(())
}

fn append_children(
    source: &str,
    parent: Element<'_, '_>,
    children: Vec<String>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if children.is_empty() {
        return Ok(());
    }
    let range = parent.range();
    let markup = &source[range.clone()];
    if markup.ends_with("/>") {
        let suffix = range.end - 2..range.end;
        let replacement = format!(">{}</{}>", children.concat(), parent.tag_name().name());
        edits.push(Edit {
            range: suffix,
            replacement,
        });
        return Ok(());
    }
    let closing = markup.rfind("</").context("missing closing XML tag")?;
    let closing_offset = range.start + closing;
    let close_line_start = source[..closing_offset]
        .rfind('\n')
        .map(|index| index + 1)
        .filter(|line_start| {
            *line_start >= range.start
                && source[*line_start..closing_offset]
                    .chars()
                    .all(char::is_whitespace)
        });
    let replacement = if let Some(line_start) = close_line_start {
        let indent = &source[line_start..closing_offset];
        let child_indent = format!("{indent}   ");
        let mut block = String::new();
        for child in children {
            block.push_str(&child_indent);
            block.push_str(&child);
            block.push('\n');
        }
        return push_edit(
            edits,
            Edit {
                range: line_start..line_start,
                replacement: block,
            },
        );
    } else {
        children.concat()
    };
    push_edit(
        edits,
        Edit {
            range: closing_offset..closing_offset,
            replacement,
        },
    )
}

fn replace_range(range: Range<usize>, replacement: String, edits: &mut Vec<Edit>) {
    edits.push(Edit { range, replacement });
}

fn push_edit(edits: &mut Vec<Edit>, edit: Edit) -> Result<()> {
    edits.push(edit);
    Ok(())
}

fn apply_edits(source: &str, mut edits: Vec<Edit>) -> Result<String> {
    // Merge insertions at the same offset; otherwise overlapping replacements
    // would make the result depend on edit order.
    edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
    let mut merged: Vec<Edit> = Vec::new();
    for edit in edits {
        if let Some(previous) = merged.last_mut() {
            if edit.range.start == edit.range.end
                && previous.range.start == previous.range.end
                && edit.range.start == previous.range.start
            {
                previous.replacement.push_str(&edit.replacement);
                continue;
            }
            ensure!(
                edit.range.start >= previous.range.end
                    || (edit.range.start == previous.range.start
                        && edit.range.end == previous.range.end),
                "overlapping configuration XML edits"
            );
            if edit.range.start == previous.range.start && edit.range.end == previous.range.end {
                bail!("conflicting configuration XML edits");
            }
        }
        merged.push(edit);
    }
    let mut output = source.to_owned();
    for edit in merged.into_iter().rev() {
        output.replace_range(edit.range, &edit.replacement);
    }
    Ok(output)
}

#[derive(Clone, Debug)]
struct Edit {
    range: Range<usize>,
    replacement: String,
}

fn escape_xml_attribute(value: &str) -> Result<String> {
    xml::attribute_value(value)
}

fn escape_xml_text(value: &str) -> Result<String> {
    // Validate all XML characters and escape markup-sensitive characters.
    let escaped = xml::attribute_value(value)?;
    Ok(escaped
        .replace("&quot;", "\"")
        .replace("&#9;", "\t")
        .replace("&#10;", "\n")
        .replace("&#13;", "\r"))
}

fn update_holder_file(
    source: &Path,
    output: &Path,
    edit: &PlacementHolderEdit,
    kind: HolderKind,
) -> Result<()> {
    let text =
        fs::read_to_string(source).with_context(|| format!("reading {}", source.display()))?;
    let updated = match kind {
        HolderKind::Board => update_board_xml(&text, edit),
        HolderKind::Panel => update_panel_xml(&text, edit),
    }
    .with_context(|| format!("editing {}", source.display()))?;
    write_configuration_xml(output, &updated)
}

enum CatalogAction<'a> {
    Add(&'a str),
    Remove(&'a str),
}

fn edit_catalog_xml(
    source: &str,
    filename: &str,
    root_name: &str,
    entry_name: &str,
    action: CatalogAction<'_>,
) -> Result<String> {
    let references = validate_catalog(source, filename, root_name, entry_name)?;
    let doc = Document::parse(source).with_context(|| format!("parsing {filename}"))?;
    let root = doc.root_element();
    let reference = match action {
        CatalogAction::Add(reference) | CatalogAction::Remove(reference) => reference.trim(),
    };
    ensure!(
        !reference.is_empty(),
        "{entry_name} reference must not be empty"
    );
    ensure!(
        !reference.chars().any(char::is_control),
        "{entry_name} reference contains a control character"
    );
    let mut edits = Vec::new();
    match action {
        CatalogAction::Add(_) => {
            ensure!(
                !references.iter().any(|value| value == reference),
                "duplicate {entry_name} reference {reference:?}"
            );
            let markup = format!(
                "<{entry_name}>{}</{entry_name}>",
                escape_xml_text(reference)?
            );
            append_children(source, root, vec![markup], &mut edits)?;
        }
        CatalogAction::Remove(_) => {
            let matches = root
                .children()
                .filter(|node| {
                    node.is_element()
                        && node.has_tag_name(entry_name)
                        && node.text().map(str::trim) == Some(reference)
                })
                .collect::<Vec<_>>();
            let entry = match matches.as_slice() {
                [] => bail!("unknown {entry_name} reference {reference:?}"),
                [entry] => *entry,
                _ => bail!("duplicate {entry_name} reference {reference:?}"),
            };
            edits.push(Edit {
                range: removable_line_range(source, entry),
                replacement: String::new(),
            });
        }
    }
    let updated = apply_edits(source, edits)?;
    validate_catalog(&updated, filename, root_name, entry_name)?;
    Ok(updated)
}

fn validate_catalog(
    source: &str,
    filename: &str,
    root_name: &str,
    entry_name: &str,
) -> Result<Vec<String>> {
    let doc = Document::parse(source).with_context(|| format!("parsing {filename}"))?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name(root_name),
        "{filename}: expected <{root_name}>, found <{}>",
        root.tag_name().name()
    );
    let mut references = Vec::new();
    for entry in root.children().filter(Node::is_element) {
        ensure!(
            entry.has_tag_name(entry_name),
            "unexpected element <{}> in {filename}",
            entry.tag_name().name()
        );
        let reference = entry
            .text()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .with_context(|| format!("{entry_name} entry in {filename} requires a file path"))?;
        references.push(reference.to_owned());
    }
    Ok(references)
}

fn removable_line_range(source: &str, node: Element<'_, '_>) -> Range<usize> {
    let range = node.range();
    let line_start = source[..range.start]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let line_end = source[range.end..]
        .find('\n')
        .map(|index| range.end + index + 1)
        .unwrap_or(source.len());
    let before = &source[line_start..range.start];
    let after = &source[range.end..line_end];
    if before.trim().is_empty() && after.trim().is_empty() {
        line_start..line_end
    } else {
        range
    }
}

fn add_catalog_reference(
    catalog: &Path,
    filename: &str,
    root_name: &str,
    entry_name: &str,
    reference: &str,
) -> Result<()> {
    let source = if catalog.exists() {
        fs::read_to_string(catalog).with_context(|| format!("reading {}", catalog.display()))?
    } else {
        format!("<{root_name}>\n</{root_name}>\n")
    };
    let updated = edit_catalog_xml(
        &source,
        filename,
        root_name,
        entry_name,
        CatalogAction::Add(reference),
    )
    .with_context(|| format!("editing {}", catalog.display()))?;
    write_configuration_xml(catalog, &updated)
}

fn remove_catalog_reference(
    catalog: &Path,
    filename: &str,
    root_name: &str,
    entry_name: &str,
    reference: &str,
) -> Result<()> {
    ensure!(
        catalog.exists(),
        "{filename} does not exist: {}",
        catalog.display()
    );
    let source =
        fs::read_to_string(catalog).with_context(|| format!("reading {}", catalog.display()))?;
    let updated = edit_catalog_xml(
        &source,
        filename,
        root_name,
        entry_name,
        CatalogAction::Remove(reference),
    )
    .with_context(|| format!("editing {}", catalog.display()))?;
    write_configuration_xml(catalog, &updated)
}
