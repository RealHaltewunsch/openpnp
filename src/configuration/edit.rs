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
use crate::model::{Board, ErrorHandling, Length, LengthUnit, Package, Panel, Part};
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

/// User-editable fields of one `parts.xml` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct PartValues {
    pub id: String,
    pub name: Option<String>,
    pub package_id: String,
    pub height: Length,
    pub through_board_depth: Length,
    pub speed: f64,
    pub pick_retry_count: u32,
}

/// User-editable fields of one `packages.xml` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct PackageValues {
    pub id: String,
    pub description: Option<String>,
    pub tape_specification: Option<String>,
    pub pick_vacuum_level: f64,
    pub place_blow_off_level: f64,
    pub compatible_nozzle_tip_ids: Vec<String>,
    pub body_width: Length,
    pub body_height: Length,
}

impl PartValues {
    pub fn validate(&self) -> Result<()> {
        validate_identifier("part", &self.id)?;
        if let Some(name) = &self.name {
            ensure_no_control_characters("part name", name)?;
        }
        ensure_no_control_characters("part package ID", &self.package_id)?;
        validate_non_negative_length("part height", self.height)?;
        validate_non_negative_length("part through-board depth", self.through_board_depth)?;
        ensure!(
            self.speed.is_finite() && self.speed > 0.0,
            "part speed must be a positive finite number"
        );
        Ok(())
    }
}

impl PackageValues {
    pub fn validate(&self) -> Result<()> {
        validate_identifier("package", &self.id)?;
        if let Some(description) = &self.description {
            ensure_no_control_characters("package description", description)?;
        }
        if let Some(tape) = &self.tape_specification {
            ensure_no_control_characters("package tape specification", tape)?;
        }
        ensure!(
            self.pick_vacuum_level.is_finite(),
            "package pick vacuum level must be finite"
        );
        ensure!(
            self.place_blow_off_level.is_finite(),
            "package place blow-off level must be finite"
        );
        validate_non_negative_length("package body width", self.body_width)?;
        validate_non_negative_length("package body height", self.body_height)?;
        ensure!(
            self.body_width.units() == self.body_height.units(),
            "package body width and height must use the same units"
        );
        let mut seen = HashSet::new();
        for tip in &self.compatible_nozzle_tip_ids {
            ensure!(
                !tip.is_empty(),
                "compatible nozzle tip ID must not be empty"
            );
            ensure!(
                tip.trim() == tip,
                "compatible nozzle tip ID must not have leading or trailing whitespace"
            );
            ensure_no_control_characters("compatible nozzle tip ID", tip)?;
            ensure!(
                seen.insert(tip.clone()),
                "duplicate compatible nozzle tip ID {tip:?}"
            );
        }
        Ok(())
    }
}

impl From<&Part> for PartValues {
    fn from(part: &Part) -> Self {
        Self {
            id: part.id.clone(),
            name: part.name.clone(),
            package_id: part.package_id.clone(),
            height: part.height,
            through_board_depth: part.through_board_depth,
            speed: part.speed,
            pick_retry_count: part.pick_retry_count,
        }
    }
}

impl From<&Package> for PackageValues {
    fn from(package: &Package) -> Self {
        Self {
            id: package.id.clone(),
            description: package.description.clone(),
            tape_specification: package.tape_specification.clone(),
            pick_vacuum_level: package.pick_vacuum_level,
            place_blow_off_level: package.place_blow_off_level,
            compatible_nozzle_tip_ids: package.compatible_nozzle_tip_ids.clone(),
            body_width: package.body_width(),
            body_height: package.body_height(),
        }
    }
}

/// Add a `<part>` entry to `parts.xml` content without touching other markup.
pub fn add_part_xml(source: &str, part: &PartValues) -> Result<String> {
    part.validate()?;
    let existing_ids = validate_parts_xml(source)?;
    ensure!(
        !existing_ids.contains(&part.id),
        "duplicate part ID {:?}",
        part.id
    );
    let doc = Document::parse(source).context("parsing source parts XML")?;
    let root = doc.root_element();
    let mut edits = Vec::new();
    append_children(source, root, vec![part_markup(part)?], &mut edits)?;
    let updated = apply_edits(source, edits)?;
    validate_parts_xml(&updated)?;
    Ok(updated)
}

/// Update an existing `<part>` entry in `parts.xml` content losslessly.
///
/// Only attributes whose parsed model value changed are rewritten; unrelated
/// markup, comments and unknown attributes stay byte-identical.
pub fn update_part_xml(source: &str, part: &PartValues) -> Result<String> {
    part.validate()?;
    validate_parts_xml(source)?;
    let doc = Document::parse(source).context("parsing source parts XML")?;
    let root = doc.root_element();
    let entry = find_unique_entry(root, "part", &part.id, "part")?;
    let existing = Part::parse(entry).with_context(|| format!("reading part {:?}", part.id))?;
    let mut edits = Vec::new();

    if existing.name != part.name {
        update_attribute(source, entry, "name", part.name.as_deref(), &mut edits)?;
    }
    if existing.package_id != part.package_id {
        let value = (!part.package_id.is_empty()).then_some(part.package_id.as_str());
        update_attribute(source, entry, "package-id", value, &mut edits)?;
    }
    if existing.height != part.height {
        let units = part.height.units().context("part height requires units")?;
        update_attribute(
            source,
            entry,
            "height-units",
            Some(units_name(units)),
            &mut edits,
        )?;
        update_number_attribute(source, entry, "height", part.height.value(), &mut edits)?;
    }
    if existing.through_board_depth != part.through_board_depth {
        let units = part
            .through_board_depth
            .units()
            .context("part through-board depth requires units")?;
        update_attribute(
            source,
            entry,
            "through-board-depth-units",
            Some(units_name(units)),
            &mut edits,
        )?;
        update_number_attribute(
            source,
            entry,
            "through-board-depth",
            part.through_board_depth.value(),
            &mut edits,
        )?;
    }
    if existing.speed != part.speed {
        update_number_attribute(source, entry, "speed", part.speed, &mut edits)?;
    }
    if existing.pick_retry_count != part.pick_retry_count {
        update_attribute(
            source,
            entry,
            "pick-retry-count",
            Some(&part.pick_retry_count.to_string()),
            &mut edits,
        )?;
    }
    let updated = apply_edits(source, edits)?;
    validate_parts_xml(&updated)?;
    Ok(updated)
}

/// Remove one `<part>` entry from `parts.xml` content.
pub fn remove_part_xml(source: &str, id: &str) -> Result<String> {
    validate_identifier("part", id)?;
    validate_parts_xml(source)?;
    let doc = Document::parse(source).context("parsing source parts XML")?;
    let root = doc.root_element();
    let entry = find_unique_entry(root, "part", id, "part")?;
    let edits = vec![Edit {
        range: removable_line_range(source, entry),
        replacement: String::new(),
    }];
    let updated = apply_edits(source, edits)?;
    validate_parts_xml(&updated)?;
    Ok(updated)
}

/// Add a `<package>` entry to `packages.xml` content without touching other markup.
pub fn add_package_xml(source: &str, package: &PackageValues) -> Result<String> {
    package.validate()?;
    let existing_ids = validate_packages_xml(source)?;
    ensure!(
        !existing_ids.contains(&package.id),
        "duplicate package ID {:?}",
        package.id
    );
    let doc = Document::parse(source).context("parsing source packages XML")?;
    let root = doc.root_element();
    let mut edits = Vec::new();
    append_children(source, root, vec![package_markup(package)?], &mut edits)?;
    let updated = apply_edits(source, edits)?;
    validate_packages_xml(&updated)?;
    Ok(updated)
}

/// Update an existing `<package>` entry in `packages.xml` content losslessly.
///
/// Description, tape, vacuum levels, body size and compatible tips are changed
/// only when their semantic value differs from the parsed entry. Footprint pads,
/// outlines, comments and legacy class attributes stay untouched.
pub fn update_package_xml(source: &str, package: &PackageValues) -> Result<String> {
    package.validate()?;
    validate_packages_xml(source)?;
    let doc = Document::parse(source).context("parsing source packages XML")?;
    let root = doc.root_element();
    let entry = find_unique_entry(root, "package", &package.id, "package")?;
    let existing =
        Package::parse(entry).with_context(|| format!("reading package {:?}", package.id))?;
    let mut edits = Vec::new();
    let mut appended = Vec::new();

    if existing.description != package.description {
        update_attribute(
            source,
            entry,
            "description",
            package.description.as_deref(),
            &mut edits,
        )?;
    }
    if existing.tape_specification != package.tape_specification {
        update_attribute(
            source,
            entry,
            "tape-specification",
            package.tape_specification.as_deref(),
            &mut edits,
        )?;
    }
    if existing.pick_vacuum_level != package.pick_vacuum_level {
        update_number_attribute(
            source,
            entry,
            "pick-vacuum-level",
            package.pick_vacuum_level,
            &mut edits,
        )?;
    }
    if existing.place_blow_off_level != package.place_blow_off_level {
        update_number_attribute(
            source,
            entry,
            "place-blow-off-level",
            package.place_blow_off_level,
            &mut edits,
        )?;
    }

    let width_units = package
        .body_width
        .units()
        .context("package body width requires units")?;
    let footprint = entry
        .children()
        .find(|node| node.is_element() && node.has_tag_name("footprint"));
    match footprint {
        Some(footprint) => {
            if existing.footprint.units != width_units {
                update_attribute(
                    source,
                    footprint,
                    "units",
                    Some(units_name(width_units)),
                    &mut edits,
                )?;
            }
            if existing.footprint.body_width != package.body_width.value() {
                update_number_attribute(
                    source,
                    footprint,
                    "body-width",
                    package.body_width.value(),
                    &mut edits,
                )?;
            }
            if existing.footprint.body_height != package.body_height.value() {
                update_number_attribute(
                    source,
                    footprint,
                    "body-height",
                    package.body_height.value(),
                    &mut edits,
                )?;
            }
        }
        None if package.body_width.value() != 0.0
            || package.body_height.value() != 0.0
            || width_units != LengthUnit::Millimeters =>
        {
            appended.push(footprint_markup(package)?);
        }
        None => {}
    }

    let existing_tips = existing
        .compatible_nozzle_tip_ids
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let new_tips = package
        .compatible_nozzle_tip_ids
        .iter()
        .map(|tip| tip.trim())
        .collect::<Vec<_>>();
    if existing_tips != new_tips {
        let lists = entry
            .children()
            .filter(|node| node.is_element() && node.has_tag_name("compatible-nozzle-tip-ids"))
            .collect::<Vec<_>>();
        if new_tips.is_empty() {
            for list in lists {
                edits.push(Edit {
                    range: removable_line_range(source, list),
                    replacement: String::new(),
                });
            }
        } else {
            let class = lists.first().and_then(|node| node.attribute("class"));
            let markup = tip_list_markup(class, &new_tips)?;
            if let Some(first) = lists.first().copied() {
                replace_range(first.range(), markup, &mut edits);
                for extra in lists.iter().skip(1).copied() {
                    edits.push(Edit {
                        range: removable_line_range(source, extra),
                        replacement: String::new(),
                    });
                }
            } else {
                appended.push(markup);
            }
        }
    }
    if !appended.is_empty() {
        append_children(source, entry, appended, &mut edits)?;
    }

    let updated = apply_edits(source, edits)?;
    validate_packages_xml(&updated)?;
    Ok(updated)
}

/// Remove one `<package>` entry from `packages.xml` content.
pub fn remove_package_xml(source: &str, id: &str) -> Result<String> {
    validate_identifier("package", id)?;
    validate_packages_xml(source)?;
    let doc = Document::parse(source).context("parsing source packages XML")?;
    let root = doc.root_element();
    let entry = find_unique_entry(root, "package", id, "package")?;
    let edits = vec![Edit {
        range: removable_line_range(source, entry),
        replacement: String::new(),
    }];
    let updated = apply_edits(source, edits)?;
    validate_packages_xml(&updated)?;
    Ok(updated)
}

/// Add a part to an existing `parts.xml`, or create the file with a standard
/// root when it does not exist yet.
pub fn add_part(catalog: impl AsRef<Path>, part: &PartValues) -> Result<()> {
    let path = catalog.as_ref();
    let source = if path.exists() {
        fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?
    } else {
        "<openpnp-parts>\n</openpnp-parts>\n".to_owned()
    };
    let updated =
        add_part_xml(&source, part).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Update an existing part in `parts.xml` and save atomically.
pub fn update_part(catalog: impl AsRef<Path>, part: &PartValues) -> Result<()> {
    let path = catalog.as_ref();
    let source = read_existing_catalog(path, "parts.xml")?;
    let updated =
        update_part_xml(&source, part).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Remove an existing part from `parts.xml` and save atomically.
pub fn remove_part(catalog: impl AsRef<Path>, id: &str) -> Result<()> {
    let path = catalog.as_ref();
    let source = read_existing_catalog(path, "parts.xml")?;
    let updated =
        remove_part_xml(&source, id).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Add a package to an existing `packages.xml`, or create the file with a
/// standard root when it does not exist yet.
pub fn add_package(catalog: impl AsRef<Path>, package: &PackageValues) -> Result<()> {
    let path = catalog.as_ref();
    let source = if path.exists() {
        fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?
    } else {
        "<openpnp-packages>\n</openpnp-packages>\n".to_owned()
    };
    let updated =
        add_package_xml(&source, package).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Update an existing package in `packages.xml` and save atomically.
pub fn update_package(catalog: impl AsRef<Path>, package: &PackageValues) -> Result<()> {
    let path = catalog.as_ref();
    let source = read_existing_catalog(path, "packages.xml")?;
    let updated = update_package_xml(&source, package)
        .with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Remove an existing package from `packages.xml` and save atomically.
pub fn remove_package(catalog: impl AsRef<Path>, id: &str) -> Result<()> {
    let path = catalog.as_ref();
    let source = read_existing_catalog(path, "packages.xml")?;
    let updated =
        remove_package_xml(&source, id).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

fn validate_identifier(kind: &str, id: &str) -> Result<()> {
    ensure!(!id.is_empty(), "{kind} ID must not be empty");
    ensure!(
        id.trim() == id,
        "{kind} ID must not have leading or trailing whitespace"
    );
    ensure_no_control_characters(&format!("{kind} ID"), id)
}

fn ensure_no_control_characters(label: &str, value: &str) -> Result<()> {
    ensure!(
        !value.chars().any(char::is_control),
        "{label} contains a control character"
    );
    Ok(())
}

fn validate_non_negative_length(label: &str, value: Length) -> Result<()> {
    ensure!(value.units().is_some(), "{label} requires units");
    ensure!(value.value().is_finite(), "{label} must be finite");
    ensure!(value.value() >= 0.0, "{label} must not be negative");
    Ok(())
}

fn validate_parts_xml(source: &str) -> Result<HashSet<String>> {
    let doc = Document::parse(source).context("parsing parts.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-parts"),
        "parts.xml: expected <openpnp-parts>, found <{}>",
        root.tag_name().name()
    );
    let mut ids = HashSet::new();
    for entry in root
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("part"))
    {
        let part = Part::parse(entry).context("reading part entry")?;
        ensure!(
            ids.insert(part.id.clone()),
            "duplicate part ID {:?}",
            part.id
        );
    }
    Ok(ids)
}

fn validate_packages_xml(source: &str) -> Result<HashSet<String>> {
    let doc = Document::parse(source).context("parsing packages.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-packages"),
        "packages.xml: expected <openpnp-packages>, found <{}>",
        root.tag_name().name()
    );
    let mut ids = HashSet::new();
    for entry in root
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("package"))
    {
        let package = Package::parse(entry).context("reading package entry")?;
        ensure!(
            ids.insert(package.id.clone()),
            "duplicate package ID {:?}",
            package.id
        );
    }
    Ok(ids)
}

fn find_unique_entry<'a, 'input>(
    root: Element<'a, 'input>,
    tag: &str,
    id: &str,
    kind: &str,
) -> Result<Element<'a, 'input>> {
    let matches = root
        .children()
        .filter(|node| {
            node.is_element() && node.has_tag_name(tag) && node.attribute("id") == Some(id)
        })
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [] => bail!("unknown {kind} {id:?}"),
        [entry] => Ok(*entry),
        _ => bail!("duplicate {kind} ID {id:?}"),
    }
}

fn part_markup(part: &PartValues) -> Result<String> {
    let mut markup = format!("<part id=\"{}\"", escape_xml_attribute(&part.id)?);
    if let Some(name) = &part.name {
        markup.push_str(&format!(" name=\"{}\"", escape_xml_attribute(name)?));
    }
    if !part.package_id.is_empty() {
        markup.push_str(&format!(
            " package-id=\"{}\"",
            escape_xml_attribute(&part.package_id)?
        ));
    }
    let height_units = part.height.units().context("part height requires units")?;
    markup.push_str(&format!(
        " height-units=\"{}\" height=\"{}\"",
        units_name(height_units),
        format_number(part.height.value())
    ));
    let depth_units = part
        .through_board_depth
        .units()
        .context("part through-board depth requires units")?;
    markup.push_str(&format!(
        " through-board-depth-units=\"{}\" through-board-depth=\"{}\"",
        units_name(depth_units),
        format_number(part.through_board_depth.value())
    ));
    markup.push_str(&format!(" speed=\"{}\"", format_number(part.speed)));
    if part.pick_retry_count != 0 {
        markup.push_str(&format!(" pick-retry-count=\"{}\"", part.pick_retry_count));
    }
    markup.push_str("/>");
    Ok(markup)
}

fn footprint_markup(package: &PackageValues) -> Result<String> {
    let units = package
        .body_width
        .units()
        .context("package body width requires units")?;
    Ok(format!(
        "<footprint units=\"{}\" body-width=\"{}\" body-height=\"{}\"/>",
        units_name(units),
        format_number(package.body_width.value()),
        format_number(package.body_height.value())
    ))
}

fn package_markup(package: &PackageValues) -> Result<String> {
    let mut markup = format!("<package id=\"{}\"", escape_xml_attribute(&package.id)?);
    if let Some(description) = &package.description {
        markup.push_str(&format!(
            " description=\"{}\"",
            escape_xml_attribute(description)?
        ));
    }
    if let Some(tape) = &package.tape_specification {
        markup.push_str(&format!(
            " tape-specification=\"{}\"",
            escape_xml_attribute(tape)?
        ));
    }
    if package.pick_vacuum_level != 0.0 {
        markup.push_str(&format!(
            " pick-vacuum-level=\"{}\"",
            format_number(package.pick_vacuum_level)
        ));
    }
    if package.place_blow_off_level != 0.0 {
        markup.push_str(&format!(
            " place-blow-off-level=\"{}\"",
            format_number(package.place_blow_off_level)
        ));
    }
    let width_units = package
        .body_width
        .units()
        .context("package body width requires units")?;
    let has_footprint = package.body_width.value() != 0.0
        || package.body_height.value() != 0.0
        || width_units != LengthUnit::Millimeters;
    let mut children = String::new();
    if has_footprint {
        children.push_str(&footprint_markup(package)?);
    }
    if !package.compatible_nozzle_tip_ids.is_empty() {
        let tips = package
            .compatible_nozzle_tip_ids
            .iter()
            .map(|tip| tip.trim())
            .collect::<Vec<_>>();
        children.push_str(&tip_list_markup(None, &tips)?);
    }
    if children.is_empty() {
        markup.push_str("/>");
        Ok(markup)
    } else {
        markup.push('>');
        markup.push_str(&children);
        markup.push_str("</package>");
        Ok(markup)
    }
}

fn tip_list_markup(class: Option<&str>, tips: &[&str]) -> Result<String> {
    let class = class.unwrap_or("java.util.ArrayList");
    let mut markup = format!(
        "<compatible-nozzle-tip-ids class=\"{}\">",
        escape_xml_attribute(class)?
    );
    for tip in tips {
        markup.push_str("<string>");
        markup.push_str(&escape_xml_text(tip)?);
        markup.push_str("</string>");
    }
    markup.push_str("</compatible-nozzle-tip-ids>");
    Ok(markup)
}

fn update_number_attribute(
    source: &str,
    node: Element<'_, '_>,
    name: &str,
    value: f64,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    let formatted = format_number(value);
    update_attribute(source, node, name, Some(&formatted), edits)
}

fn read_existing_catalog(path: &Path, filename: &str) -> Result<String> {
    ensure!(
        path.exists(),
        "{filename} does not exist: {}",
        path.display()
    );
    fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}
