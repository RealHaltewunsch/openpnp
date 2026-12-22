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

/// A user-editable feeder location with explicit units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FeederLocation {
    pub units: LengthUnit,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub rotation: f64,
}

impl FeederLocation {
    fn validate(&self) -> Result<()> {
        for (name, value) in [
            ("x", self.x),
            ("y", self.y),
            ("z", self.z),
            ("rotation", self.rotation),
        ] {
            ensure!(value.is_finite(), "feeder location {name} must be finite");
        }
        Ok(())
    }

    fn from_node(node: Element<'_, '_>) -> Result<Self> {
        let units_name = xml::required(node, "units")?;
        let units = LengthUnit::parse(units_name)
            .with_context(|| format!("invalid feeder location units {units_name:?}"))?;
        let coordinate = |name: &str| -> Result<f64> {
            match node.attribute(name) {
                Some(raw) => {
                    let value = raw
                        .trim()
                        .parse::<f64>()
                        .with_context(|| format!("invalid feeder location {name} {raw:?}"))?;
                    ensure!(value.is_finite(), "non-finite feeder location {name}");
                    Ok(value)
                }
                None => Ok(0.0),
            }
        };
        Ok(Self {
            units,
            x: coordinate("x")?,
            y: coordinate("y")?,
            z: coordinate("z")?,
            rotation: coordinate("rotation")?,
        })
    }
}

/// Class-specific feeder settings edited without touching other XML.
///
/// `None` means the attribute or child element is absent. Existing values save
/// exactly what was parsed, so an edit that changes another field leaves
/// unrelated attributes, pipelines and legacy markup byte-identical.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeederSettings {
    pub vision_enabled: Option<bool>,
    pub actuator_name: Option<String>,
    pub actuator_value: Option<f64>,
    pub post_pick_actuator_name: Option<String>,
    pub post_pick_actuator_value: Option<f64>,
    pub move_before_feed: Option<bool>,
    pub recycle_support: Option<bool>,
    pub tape_type: Option<String>,
    pub part_pitch: Option<Length>,
    pub tape_width: Option<Length>,
    pub feed_pitch: Option<Length>,
    pub feed_multiplier: Option<u64>,
    pub address: Option<String>,
    pub pitch: Option<i32>,
    pub cover_type: Option<String>,
    pub cover_actuation: Option<String>,
    pub pocket_count: Option<i32>,
    pub first_pocket: Option<i32>,
    pub last_pocket: Option<i32>,
    pub pocket_pitch: Option<Length>,
    pub pocket_size: Option<Length>,
    pub feeder_extent: Option<Length>,
    pub tray_count_x: Option<i32>,
    pub tray_count_y: Option<i32>,
    pub peel_off_actuator_name: Option<String>,
    pub drag_vision_enabled: Option<bool>,
    pub vision_template_image_name: Option<String>,
    pub feed_speed: Option<f64>,
    pub backoff_distance: Option<Length>,
    pub feed_start_location: Option<FeederLocation>,
    pub feed_end_location: Option<FeederLocation>,
    pub feed_mid1_location: Option<FeederLocation>,
    pub feed_mid2_location: Option<FeederLocation>,
    pub feed_mid3_location: Option<FeederLocation>,
    pub hole1_location: Option<FeederLocation>,
    pub hole2_location: Option<FeederLocation>,
    pub reference_hole_location: Option<FeederLocation>,
    pub last_hole_location: Option<FeederLocation>,
    pub reference_hole_to_part_linear: Option<Length>,
    pub max_feed_count: Option<u64>,
    pub extrapolation_distance: Option<Length>,
    pub parallax_diameter: Option<Length>,
    pub parallax_angle: Option<f64>,
    pub standard_eia_481: Option<bool>,
    pub fiducial1_location: Option<FeederLocation>,
    pub fiducial2_location: Option<FeederLocation>,
    pub fiducial3_location: Option<FeederLocation>,
    pub tape_length: Option<Length>,
    pub pocket_centerline: Option<Length>,
    pub sprocket_pitch: Option<Length>,
    pub edge_open_distance: Option<Length>,
    pub edge_closed_distance: Option<Length>,
    pub push_z_offset: Option<Length>,
    pub push_speed: Option<f64>,
    pub calibration_trigger: Option<String>,
    pub feeder_no: Option<i32>,
    pub feeders_total: Option<i32>,
    pub feeder_group_name: Option<String>,
    pub normalize: Option<bool>,
    pub tray_offsets: Option<FeederLocation>,
    pub component_rotation_in_tray: Option<f64>,
    pub photon_hardware_id: Option<String>,
    pub photon_part_pitch: Option<i32>,
    pub photon_offset: Option<FeederLocation>,
    pub move_while_feeding: Option<bool>,
    pub heap_drop_box_id: Option<String>,
    pub heap_box_depth: Option<f64>,
    pub heap_last_feed_depth: Option<f64>,
    pub heap_required_vacuum_difference: Option<i32>,
    pub heap_throw_away_failed_feeds: Option<i32>,
    pub heap_poke_for_parts: Option<bool>,
    pub way1_location: Option<FeederLocation>,
    pub way2_location: Option<FeederLocation>,
    pub way3_location: Option<FeederLocation>,
}

/// User-editable fields of one `<feeder>` entry in `machine.xml`.
#[derive(Clone, Debug, PartialEq)]
pub struct FeederValues {
    pub id: String,
    pub name: Option<String>,
    pub class_name: String,
    pub enabled: bool,
    pub part_id: Option<String>,
    pub feed_retry_count: u32,
    pub pick_retry_count: u32,
    pub feed_options: crate::feeder::FeedOptions,
    pub feed_count: Option<u64>,
    pub location: Option<FeederLocation>,
    pub settings: FeederSettings,
}

impl FeederValues {
    /// Build a new feeder with sensible defaults for the selected class.
    pub fn default_for_class(id: impl Into<String>, class_name: &str) -> Self {
        let class_name = canonical_feeder_class(class_name.trim());
        let short = feeder_short_class(&class_name);
        let mut settings = FeederSettings::default();
        let mut feed_count = None;
        match short {
            "ReferenceAutoFeeder" => {
                settings.actuator_value = Some(0.0);
                settings.post_pick_actuator_value = Some(0.0);
                settings.move_before_feed = Some(false);
                settings.recycle_support = Some(false);
            }
            "ReferenceStripFeeder" => {
                feed_count = Some(0);
                settings.vision_enabled = Some(true);
                settings.tape_type = Some("WhitePaper".to_owned());
                settings.part_pitch = Some(Length::new(4.0, LengthUnit::Millimeters));
                settings.tape_width = Some(Length::new(8.0, LengthUnit::Millimeters));
            }
            "ReferencePushPullFeeder" => {
                feed_count = Some(0);
                settings.feed_multiplier = Some(1);
                settings.part_pitch = Some(Length::new(4.0, LengthUnit::Millimeters));
                settings.feed_pitch = Some(Length::new(4.0, LengthUnit::Millimeters));
                let zero = FeederLocation {
                    units: LengthUnit::Millimeters,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    rotation: 0.0,
                };
                settings.hole1_location = Some(zero);
                settings.hole2_location = Some(FeederLocation { y: 4.0, ..zero });
                settings.feed_start_location = Some(zero);
                settings.feed_mid1_location = Some(zero);
                settings.feed_mid2_location = Some(zero);
                settings.feed_mid3_location = Some(zero);
                settings.feed_end_location = Some(zero);
            }
            "ReferenceDragFeeder" | "ReferenceLeverFeeder" => {
                let zero = FeederLocation {
                    units: LengthUnit::Millimeters,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    rotation: 0.0,
                };
                settings.part_pitch = Some(Length::new(4.0, LengthUnit::Millimeters));
                settings.feed_speed = Some(1.0);
                settings.feed_start_location = Some(zero);
                settings.feed_end_location = Some(FeederLocation { y: 4.0, ..zero });
                settings.drag_vision_enabled = Some(false);
            }
            "BlindsFeeder" => {
                feed_count = Some(0);
                settings.vision_enabled = Some(true);
                settings.cover_type = Some("BlindsCover".to_owned());
                settings.cover_actuation = Some("OpenOnJobStart".to_owned());
                settings.pocket_count = Some(1);
                settings.first_pocket = Some(1);
                settings.last_pocket = Some(1);
                settings.pocket_pitch = Some(Length::new(4.0, LengthUnit::Millimeters));
                settings.pocket_size = Some(Length::new(2.0, LengthUnit::Millimeters));
                settings.feeder_extent = Some(Length::new(4.0, LengthUnit::Millimeters));
            }
            "ReferenceTrayFeeder" | "ReferenceRotatedTrayFeeder" => {
                feed_count = Some(0);
                settings.tray_count_x = Some(1);
                settings.tray_count_y = Some(1);
                if short == "ReferenceRotatedTrayFeeder" {
                    settings.component_rotation_in_tray = Some(0.0);
                }
            }
            "PhotonFeeder" => {
                settings.photon_part_pitch = Some(4);
                settings.move_while_feeding = Some(true);
            }
            "ReferenceHeapFeeder" => {
                settings.heap_box_depth = Some(-25.0);
                settings.heap_required_vacuum_difference = Some(150);
                settings.heap_throw_away_failed_feeds = Some(9);
                settings.heap_poke_for_parts = Some(false);
            }
            "RapidFeeder" => settings.pitch = Some(4),
            _ => {}
        }
        Self {
            id: id.into(),
            name: None,
            class_name,
            enabled: true,
            part_id: None,
            feed_retry_count: 3,
            pick_retry_count: 3,
            feed_options: crate::feeder::FeedOptions::Normal,
            feed_count,
            location: Some(FeederLocation {
                units: LengthUnit::Millimeters,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                rotation: 0.0,
            }),
            settings,
        }
    }

    pub fn class_short_name(&self) -> &str {
        feeder_short_class(&self.class_name)
    }

    pub fn validate(&self) -> Result<()> {
        validate_identifier("feeder", &self.id)?;
        if let Some(name) = &self.name {
            ensure_no_control_characters("feeder name", name)?;
        }
        ensure!(
            !self.class_name.trim().is_empty(),
            "feeder class name must not be empty"
        );
        ensure!(
            self.class_name.trim() == self.class_name,
            "feeder class name must not have leading or trailing whitespace"
        );
        ensure_no_control_characters("feeder class name", &self.class_name)?;
        if let Some(part_id) = &self.part_id {
            ensure!(
                !part_id.trim().is_empty(),
                "feeder part ID must not be empty"
            );
            ensure!(
                part_id.trim() == part_id,
                "feeder part ID must not have leading or trailing whitespace"
            );
            ensure_no_control_characters("feeder part ID", part_id)?;
        }
        if let Some(location) = &self.location {
            location.validate()?;
        }
        let settings = &self.settings;
        for (label, value) in [
            ("actuator name", settings.actuator_name.as_deref()),
            (
                "post-pick actuator name",
                settings.post_pick_actuator_name.as_deref(),
            ),
            ("tape type", settings.tape_type.as_deref()),
            ("Rapid feeder address", settings.address.as_deref()),
            ("cover type", settings.cover_type.as_deref()),
            ("cover actuation", settings.cover_actuation.as_deref()),
            (
                "peel-off actuator name",
                settings.peel_off_actuator_name.as_deref(),
            ),
            (
                "vision template image name",
                settings.vision_template_image_name.as_deref(),
            ),
            ("feeder group name", settings.feeder_group_name.as_deref()),
            ("Photon hardware ID", settings.photon_hardware_id.as_deref()),
            ("Heap drop-box ID", settings.heap_drop_box_id.as_deref()),
            (
                "calibration trigger",
                settings.calibration_trigger.as_deref(),
            ),
        ] {
            if let Some(value) = value {
                ensure_no_control_characters(label, value)?;
            }
        }
        if let Some(trigger) = &settings.calibration_trigger {
            ensure!(
                matches!(
                    trigger.as_str(),
                    "None" | "OnFirstUse" | "UntilConfident" | "OnEachTapeFeed"
                ),
                "invalid calibration-trigger {trigger:?}"
            );
        }
        if let Some(cover_type) = &settings.cover_type {
            ensure!(
                matches!(cover_type.as_str(), "NoCover" | "BlindsCover" | "PushCover"),
                "invalid cover-type {cover_type:?}"
            );
        }
        if let Some(cover_actuation) = &settings.cover_actuation {
            ensure!(
                matches!(
                    cover_actuation.as_str(),
                    "Manual" | "CheckOpen" | "OpenOnFirstUse" | "OpenOnJobStart"
                ),
                "invalid cover-actuation {cover_actuation:?}"
            );
        }
        for (label, value) in [
            ("actuator value", settings.actuator_value),
            (
                "post-pick actuator value",
                settings.post_pick_actuator_value,
            ),
            ("feed speed", settings.feed_speed),
            ("parallax angle", settings.parallax_angle),
            ("push speed", settings.push_speed),
            (
                "tray component rotation",
                settings.component_rotation_in_tray,
            ),
            ("Heap box depth", settings.heap_box_depth),
            ("Heap last feed depth", settings.heap_last_feed_depth),
        ] {
            if let Some(value) = value {
                ensure!(value.is_finite(), "feeder {label} must be finite");
            }
        }
        if let Some(speed) = settings.feed_speed {
            ensure!(speed > 0.0, "feeder feed speed must be positive");
        }
        if let Some(speed) = settings.push_speed {
            ensure!(speed > 0.0, "feeder push speed must be positive");
        }
        for (label, value) in [
            ("part pitch", settings.part_pitch),
            ("tape width", settings.tape_width),
            ("feed pitch", settings.feed_pitch),
            ("pocket pitch", settings.pocket_pitch),
            ("pocket size", settings.pocket_size),
            ("feeder extent", settings.feeder_extent),
            ("backoff distance", settings.backoff_distance),
            (
                "reference hole to part linear",
                settings.reference_hole_to_part_linear,
            ),
            ("extrapolation distance", settings.extrapolation_distance),
            ("parallax diameter", settings.parallax_diameter),
            ("tape length", settings.tape_length),
            ("pocket centerline", settings.pocket_centerline),
            ("sprocket pitch", settings.sprocket_pitch),
            ("edge open distance", settings.edge_open_distance),
            ("edge closed distance", settings.edge_closed_distance),
            ("push Z offset", settings.push_z_offset),
        ] {
            if let Some(value) = value {
                ensure!(value.units().is_some(), "feeder {label} requires units");
                ensure!(
                    value.value().is_finite() && value.value() >= 0.0,
                    "feeder {label} must be a finite non-negative length"
                );
            }
        }
        for (label, value) in [
            ("feed start location", settings.feed_start_location),
            ("feed end location", settings.feed_end_location),
            ("feed mid 1 location", settings.feed_mid1_location),
            ("feed mid 2 location", settings.feed_mid2_location),
            ("feed mid 3 location", settings.feed_mid3_location),
            ("hole 1 location", settings.hole1_location),
            ("hole 2 location", settings.hole2_location),
            ("reference hole location", settings.reference_hole_location),
            ("last hole location", settings.last_hole_location),
            ("fiducial 1 location", settings.fiducial1_location),
            ("fiducial 2 location", settings.fiducial2_location),
            ("fiducial 3 location", settings.fiducial3_location),
            ("tray offsets", settings.tray_offsets),
            ("Photon offset", settings.photon_offset),
            ("waypoint 1", settings.way1_location),
            ("waypoint 2", settings.way2_location),
            ("waypoint 3", settings.way3_location),
        ] {
            if let Some(location) = value {
                location
                    .validate()
                    .with_context(|| format!("feeder {label}"))?;
            }
        }
        if let Some(pitch) = settings.sprocket_pitch {
            ensure!(
                pitch.value() > 0.0,
                "feeder sprocket pitch must be positive"
            );
        }
        if let Some(pitch) = settings.photon_part_pitch {
            ensure!(pitch > 0, "feeder Photon part pitch must be positive");
        }
        for (label, value) in [
            ("feeder number", settings.feeder_no),
            ("feeders total", settings.feeders_total),
            (
                "Heap required vacuum difference",
                settings.heap_required_vacuum_difference,
            ),
            (
                "Heap failed-feed drop-box cleanup count",
                settings.heap_throw_away_failed_feeds,
            ),
        ] {
            if let Some(value) = value {
                ensure!(value >= 0, "feeder {label} must not be negative");
            }
        }
        if let Some(multiplier) = settings.feed_multiplier {
            ensure!(multiplier > 0, "feeder feed-multiplier must be positive");
        }
        if let Some(count) = settings.pocket_count {
            ensure!(count >= 0, "feeder pocket-count must not be negative");
        }
        if let Some(first) = settings.first_pocket {
            ensure!(first >= 1, "feeder first-pocket must be at least 1");
        }
        if let Some(last) = settings.last_pocket {
            ensure!(last >= 0, "feeder last-pocket must not be negative");
        }
        for (label, value) in [
            ("tray count X", settings.tray_count_x),
            ("tray count Y", settings.tray_count_y),
        ] {
            if let Some(value) = value {
                ensure!(value >= 1, "feeder {label} must be at least 1");
            }
        }
        Ok(())
    }

    /// Read one saved feeder from complete `machine.xml` content.
    pub fn from_xml(source: &str, id: &str) -> Result<Self> {
        let doc = Document::parse(source).context("parsing machine.xml")?;
        let root = doc.root_element();
        ensure!(
            root.has_tag_name("openpnp-machine"),
            "machine.xml: expected <openpnp-machine>, found <{}>",
            root.tag_name().name()
        );
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let feeds = xml::child(machine, "feeders").context("missing <feeders> element")?;
        let matches = feeds
            .children()
            .filter(|node| node.is_element() && node.has_tag_name("feeder"))
            .filter(|node| node.attribute("id") == Some(id))
            .collect::<Vec<_>>();
        match matches.as_slice() {
            [] => bail!("unknown feeder {id:?}"),
            [entry] => Self::from_node(*entry),
            _ => bail!("duplicate feeder ID {id:?}"),
        }
    }

    fn from_node(node: Element<'_, '_>) -> Result<Self> {
        let id = xml::required(node, "id")?.to_owned();
        let version = node
            .attribute("version")
            .map(|raw| {
                raw.trim()
                    .parse::<f64>()
                    .with_context(|| format!("feeder {id} invalid version {raw:?}"))
            })
            .transpose()?
            .unwrap_or(1.0);
        ensure!(version.is_finite(), "feeder {id} version must be finite");
        let parse_retry = |name: &str, default: i32| -> Result<i32> {
            node.attribute(name)
                .map(|raw| {
                    raw.trim()
                        .parse::<i32>()
                        .with_context(|| format!("feeder {id} invalid {name} {raw:?}"))
                })
                .transpose()
                .map(|value| value.unwrap_or(default))
        };
        let (feed_retry, pick_retry) = if version == 1.0 {
            (parse_retry("retry-count", 3)?, 0)
        } else {
            (
                parse_retry("feed-retry-count", 3)?,
                parse_retry("pick-retry-count", 3)?,
            )
        };
        let feed_retry_count = u32::try_from(feed_retry)
            .with_context(|| format!("feeder {id} feed-retry-count must not be negative"))?;
        let pick_retry_count = u32::try_from(pick_retry)
            .with_context(|| format!("feeder {id} pick-retry-count must not be negative"))?;
        let feed_options =
            crate::feeder::FeedOptions::parse(node.attribute("feed-options").unwrap_or("Normal"))
                .with_context(|| format!("feeder {id} feed-options"))?;
        let feed_count = optional_u64_attr(node, "feed-count")
            .with_context(|| format!("feeder {id} feed-count"))?;
        let location = xml::child(node, "location")
            .map(FeederLocation::from_node)
            .transpose()
            .with_context(|| format!("feeder {id} location"))?;
        let short_class = feeder_short_class(node.attribute("class").unwrap_or_default());
        let vision = xml::child(node, "vision");
        let drag_vision_enabled = match vision {
            Some(vision) => optional_bool_attr(vision, "enabled")
                .with_context(|| format!("feeder {id} vision enabled"))?,
            None => None,
        };
        let vision_template_image_name = vision.and_then(|vision| {
            optional_string_attr(vision, "template-image-name")
                .or_else(|| optional_string_attr(vision, "templateImageName"))
        });
        let feed_speed = if let Some(child) = xml::child(node, "feed-speed") {
            let raw = child.text().unwrap_or("");
            Some(
                raw.trim()
                    .parse::<f64>()
                    .with_context(|| format!("feeder {id} invalid feed-speed {raw:?}"))?,
            )
        } else {
            optional_f64_attr(node, "feed-speed")
                .with_context(|| format!("feeder {id} feed-speed"))?
        };
        let parallax_angle = if let Some(child) = xml::child(node, "parallax-angle") {
            let raw = child.text().unwrap_or("");
            Some(
                raw.trim()
                    .parse::<f64>()
                    .with_context(|| format!("feeder {id} invalid parallax-angle {raw:?}"))?,
            )
        } else {
            optional_f64_attr(node, "parallax-angle")
                .with_context(|| format!("feeder {id} parallax-angle"))?
        };
        let settings = FeederSettings {
            vision_enabled: optional_bool_attr(node, "vision-enabled")
                .with_context(|| format!("feeder {id} vision-enabled"))?,
            actuator_name: optional_string_attr(node, "actuator-name"),
            actuator_value: optional_f64_attr(node, "actuator-value")
                .with_context(|| format!("feeder {id} actuator-value"))?,
            post_pick_actuator_name: optional_string_attr(node, "post-pick-actuator-name"),
            post_pick_actuator_value: optional_f64_attr(node, "post-pick-actuator-value")
                .with_context(|| format!("feeder {id} post-pick-actuator-value"))?,
            move_before_feed: optional_bool_attr(node, "move-before-feed")
                .with_context(|| format!("feeder {id} move-before-feed"))?,
            recycle_support: optional_bool_attr(node, "recycle-support")
                .with_context(|| format!("feeder {id} recycle-support"))?,
            tape_type: optional_string_attr(node, "tape-type"),
            part_pitch: optional_length_child(node, "part-pitch")
                .with_context(|| format!("feeder {id} part-pitch"))?,
            tape_width: optional_length_child(node, "tape-width")
                .with_context(|| format!("feeder {id} tape-width"))?,
            feed_pitch: optional_length_child(node, "feed-pitch")
                .with_context(|| format!("feeder {id} feed-pitch"))?,
            feed_multiplier: optional_u64_attr(node, "feed-multiplier")
                .with_context(|| format!("feeder {id} feed-multiplier"))?,
            address: optional_string_attr(node, "address"),
            pitch: optional_i32_attr(node, "pitch")
                .with_context(|| format!("feeder {id} pitch"))?,
            cover_type: optional_string_attr(node, "cover-type"),
            cover_actuation: optional_string_attr(node, "cover-actuation"),
            pocket_count: optional_i32_attr(node, "pocket-count")
                .with_context(|| format!("feeder {id} pocket-count"))?,
            first_pocket: optional_i32_attr(node, "first-pocket")
                .with_context(|| format!("feeder {id} first-pocket"))?,
            last_pocket: optional_i32_attr(node, "last-pocket")
                .with_context(|| format!("feeder {id} last-pocket"))?,
            pocket_pitch: optional_length_child(node, "pocket-pitch")
                .with_context(|| format!("feeder {id} pocket-pitch"))?,
            pocket_size: optional_length_child(node, "pocket-size")
                .with_context(|| format!("feeder {id} pocket-size"))?,
            feeder_extent: optional_length_child(node, "feeder-extent")
                .with_context(|| format!("feeder {id} feeder-extent"))?,
            tray_count_x: if short_class == "ReferenceRotatedTrayFeeder" {
                optional_i32_attr(node, "tray-count-cols")
            } else {
                optional_i32_attr(node, "tray-count-x")
            }
            .with_context(|| format!("feeder {id} tray count X"))?,
            tray_count_y: if short_class == "ReferenceRotatedTrayFeeder" {
                optional_i32_attr(node, "tray-count-rows")
            } else {
                optional_i32_attr(node, "tray-count-y")
            }
            .with_context(|| format!("feeder {id} tray count Y"))?,
            peel_off_actuator_name: optional_string_attr(node, "peel-off-actuator-name"),
            drag_vision_enabled,
            vision_template_image_name,
            feed_speed,
            backoff_distance: optional_length_child(node, "backoff-distance")
                .with_context(|| format!("feeder {id} backoff-distance"))?,
            feed_start_location: optional_location_child(node, "feed-start-location")
                .with_context(|| format!("feeder {id} feed-start-location"))?,
            feed_end_location: optional_location_child(node, "feed-end-location")
                .with_context(|| format!("feeder {id} feed-end-location"))?,
            feed_mid1_location: optional_location_child(node, "feed-mid-1-location")
                .with_context(|| format!("feeder {id} feed-mid-1-location"))?,
            feed_mid2_location: optional_location_child(node, "feed-mid-2-location")
                .with_context(|| format!("feeder {id} feed-mid-2-location"))?,
            feed_mid3_location: optional_location_child(node, "feed-mid-3-location")
                .with_context(|| format!("feeder {id} feed-mid-3-location"))?,
            hole1_location: optional_location_child(node, "hole-1-location")
                .with_context(|| format!("feeder {id} hole-1-location"))?,
            hole2_location: optional_location_child(node, "hole-2-location")
                .with_context(|| format!("feeder {id} hole-2-location"))?,
            reference_hole_location: optional_location_child(node, "reference-hole-location")
                .with_context(|| format!("feeder {id} reference-hole-location"))?,
            last_hole_location: optional_location_child(node, "last-hole-location")
                .with_context(|| format!("feeder {id} last-hole-location"))?,
            reference_hole_to_part_linear: optional_length_child(
                node,
                "reference-hole-to-part-linear",
            )
            .with_context(|| format!("feeder {id} reference-hole-to-part-linear"))?,
            max_feed_count: optional_u64_attr(node, "max-feed-count")
                .with_context(|| format!("feeder {id} max-feed-count"))?,
            extrapolation_distance: optional_length_child(node, "extrapolation-distance")
                .with_context(|| format!("feeder {id} extrapolation-distance"))?,
            parallax_diameter: optional_length_child(node, "parallax-diameter")
                .with_context(|| format!("feeder {id} parallax-diameter"))?,
            parallax_angle,
            standard_eia_481: optional_alias_bool_attr(
                node,
                &["standard-eia-481", "standard-eia481"],
            )
            .with_context(|| format!("feeder {id} standard-eia-481"))?,
            fiducial1_location: optional_location_child(node, "fiducial-1-location")
                .with_context(|| format!("feeder {id} fiducial-1-location"))?,
            fiducial2_location: optional_location_child(node, "fiducial-2-location")
                .with_context(|| format!("feeder {id} fiducial-2-location"))?,
            fiducial3_location: optional_location_child(node, "fiducial-3-location")
                .with_context(|| format!("feeder {id} fiducial-3-location"))?,
            tape_length: optional_length_child(node, "tape-length")
                .with_context(|| format!("feeder {id} tape-length"))?,
            pocket_centerline: optional_length_child(node, "pocket-centerline")
                .with_context(|| format!("feeder {id} pocket-centerline"))?,
            sprocket_pitch: optional_length_child(node, "sprocket-pitch")
                .with_context(|| format!("feeder {id} sprocket-pitch"))?,
            edge_open_distance: optional_length_child(node, "edge-open-distance")
                .with_context(|| format!("feeder {id} edge-open-distance"))?,
            edge_closed_distance: optional_length_child(node, "edge-closed-distance")
                .with_context(|| format!("feeder {id} edge-closed-distance"))?,
            push_z_offset: optional_length_child(node, "push-z-offset")
                .with_context(|| format!("feeder {id} push-z-offset"))?,
            push_speed: optional_f64_attr(node, "push-speed")
                .with_context(|| format!("feeder {id} push-speed"))?,
            calibration_trigger: optional_string_attr(node, "calibration-trigger"),
            feeder_no: optional_i32_attr(node, "feeder-no")
                .with_context(|| format!("feeder {id} feeder-no"))?,
            feeders_total: optional_i32_attr(node, "feeders-total")
                .with_context(|| format!("feeder {id} feeders-total"))?,
            feeder_group_name: optional_string_attr(node, "feeder-group-name"),
            normalize: optional_bool_attr(node, "normalize")
                .with_context(|| format!("feeder {id} normalize"))?,
            tray_offsets: optional_location_child(node, "offsets")
                .with_context(|| format!("feeder {id} offsets"))?,
            component_rotation_in_tray: optional_f64_attr(node, "component-rotation-in-tray")
                .with_context(|| format!("feeder {id} component-rotation-in-tray"))?,
            photon_hardware_id: optional_alias_string_attr(node, &["hardware-id", "hardwareId"]),
            photon_part_pitch: optional_alias_i32_attr(node, &["part-pitch", "partPitch"])
                .with_context(|| format!("feeder {id} part-pitch"))?,
            photon_offset: optional_location_child(node, "offset")
                .with_context(|| format!("feeder {id} offset"))?,
            move_while_feeding: optional_text_bool_child_or_attr(
                node,
                &["move-while-feeding", "moveWhileFeeding"],
                &["move-while-feeding", "moveWhileFeeding"],
            )
            .with_context(|| format!("feeder {id} move-while-feeding"))?,
            heap_drop_box_id: optional_alias_string_attr(node, &["drop-box-id", "dropBoxId"]),
            heap_box_depth: optional_alias_f64_attr(node, &["box-depth", "boxDepth"])
                .with_context(|| format!("feeder {id} box-depth"))?,
            heap_last_feed_depth: optional_alias_f64_attr(
                node,
                &["last-feed-depth", "lastFeedDepth"],
            )
            .with_context(|| format!("feeder {id} last-feed-depth"))?,
            heap_required_vacuum_difference: optional_alias_i32_attr(
                node,
                &["required-vacuum-difference", "requiredVacuumDifference"],
            )
            .with_context(|| format!("feeder {id} required-vacuum-difference"))?,
            heap_throw_away_failed_feeds: optional_alias_i32_attr(
                node,
                &[
                    "throw-away-drop-box-content-after-failed-feeds",
                    "throwAwayDropBoxContentAfterFailedFeeds",
                ],
            )
            .with_context(|| {
                format!("feeder {id} throw-away-drop-box-content-after-failed-feeds")
            })?,
            heap_poke_for_parts: optional_text_bool_child_or_attr(
                node,
                &["poke-for-parts", "pokeForParts"],
                &["poke-for-parts", "pokeForParts"],
            )
            .with_context(|| format!("feeder {id} poke-for-parts"))?,
            way1_location: optional_location_child(node, "way1")
                .with_context(|| format!("feeder {id} way1"))?,
            way2_location: optional_location_child(node, "way2")
                .with_context(|| format!("feeder {id} way2"))?,
            way3_location: optional_location_child(node, "way3")
                .with_context(|| format!("feeder {id} way3"))?,
        };
        let enabled = xml::bool_attr(node, "enabled", false)
            .with_context(|| format!("feeder {id} enabled"))?;
        Ok(Self {
            id,
            name: optional_string_attr(node, "name"),
            class_name: node
                .attribute("class")
                .map(str::trim)
                .unwrap_or_default()
                .to_owned(),
            enabled,
            part_id: optional_string_attr(node, "part-id"),
            feed_retry_count,
            pick_retry_count,
            feed_options,
            feed_count,
            location,
            settings,
        })
    }
}

fn canonical_feeder_class(class_name: &str) -> String {
    if class_name.is_empty() || class_name.contains('.') {
        return class_name.to_owned();
    }
    match class_name {
        "RapidFeeder" => "org.openpnp.machine.rapidplacer.RapidFeeder".to_owned(),
        "PhotonFeeder" => "org.openpnp.machine.photon.PhotonFeeder".to_owned(),
        other => format!("org.openpnp.machine.reference.feeder.{other}"),
    }
}

fn feeder_short_class(class_name: &str) -> &str {
    class_name.rsplit('.').next().unwrap_or(class_name)
}

fn optional_string_attr(node: Element<'_, '_>, name: &str) -> Option<String> {
    node.attribute(name)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn optional_bool_attr(node: Element<'_, '_>, name: &str) -> Result<Option<bool>> {
    node.attribute(name).map(xml::boolean).transpose()
}

fn optional_f64_attr(node: Element<'_, '_>, name: &str) -> Result<Option<f64>> {
    node.attribute(name)
        .map(|raw| {
            let value = raw
                .trim()
                .parse::<f64>()
                .with_context(|| format!("invalid {name} {raw:?}"))?;
            ensure!(value.is_finite(), "non-finite {name}");
            Ok(value)
        })
        .transpose()
}

fn optional_u64_attr(node: Element<'_, '_>, name: &str) -> Result<Option<u64>> {
    node.attribute(name)
        .map(|raw| {
            raw.trim()
                .parse::<u64>()
                .with_context(|| format!("invalid {name} {raw:?}"))
        })
        .transpose()
}

fn optional_i32_attr(node: Element<'_, '_>, name: &str) -> Result<Option<i32>> {
    node.attribute(name)
        .map(|raw| {
            raw.trim()
                .parse::<i32>()
                .with_context(|| format!("invalid {name} {raw:?}"))
        })
        .transpose()
}

fn optional_location_child(node: Element<'_, '_>, name: &str) -> Result<Option<FeederLocation>> {
    let Some(child) = xml::child(node, name) else {
        return Ok(None);
    };
    Ok(Some(
        FeederLocation::from_node(child).with_context(|| format!("reading <{name}> location"))?,
    ))
}

fn optional_alias_string_attr(node: Element<'_, '_>, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find_map(|name| optional_string_attr(node, name))
}

fn optional_alias_bool_attr(node: Element<'_, '_>, names: &[&str]) -> Result<Option<bool>> {
    names
        .iter()
        .find_map(|name| node.attribute(*name).map(|raw| (*name, raw)))
        .map(|(name, raw)| xml::boolean(raw).with_context(|| format!("invalid {name} {raw:?}")))
        .transpose()
}

fn optional_alias_f64_attr(node: Element<'_, '_>, names: &[&str]) -> Result<Option<f64>> {
    names
        .iter()
        .find_map(|name| node.attribute(*name).map(|raw| (*name, raw)))
        .map(|(name, raw)| {
            let value = raw
                .trim()
                .parse::<f64>()
                .with_context(|| format!("invalid {name} {raw:?}"))?;
            ensure!(value.is_finite(), "non-finite {name}");
            Ok(value)
        })
        .transpose()
}

fn optional_alias_i32_attr(node: Element<'_, '_>, names: &[&str]) -> Result<Option<i32>> {
    names
        .iter()
        .find_map(|name| node.attribute(*name).map(|raw| (*name, raw)))
        .map(|(name, raw)| {
            raw.trim()
                .parse::<i32>()
                .with_context(|| format!("invalid {name} {raw:?}"))
        })
        .transpose()
}

fn optional_text_bool_child_or_attr(
    node: Element<'_, '_>,
    child_names: &[&str],
    attr_names: &[&str],
) -> Result<Option<bool>> {
    if let Some(child) = child_names.iter().find_map(|name| xml::child(node, name)) {
        let raw = child.text().unwrap_or("");
        return xml::boolean(raw)
            .map(Some)
            .with_context(|| format!("invalid <{}> value {raw:?}", child.tag_name().name()));
    }
    optional_alias_bool_attr(node, attr_names)
}

fn optional_length_child(node: Element<'_, '_>, name: &str) -> Result<Option<Length>> {
    let Some(child) = xml::child(node, name) else {
        return Ok(None);
    };
    let units_name = xml::required(child, "units")?;
    let units = LengthUnit::parse(units_name)
        .with_context(|| format!("invalid {name} units {units_name:?}"))?;
    let raw = xml::required(child, "value")?;
    let value = raw
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid {name} value {raw:?}"))?;
    ensure!(value.is_finite(), "non-finite {name}");
    Ok(Some(Length::new(value, units)))
}

/// List all saved `<feeder>` entries from complete `machine.xml` content.
pub fn feeder_values_xml(source: &str) -> Result<Vec<FeederValues>> {
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let Some(feeds) = xml::child(machine, "feeders") else {
        return Ok(Vec::new());
    };
    let mut values = Vec::new();
    let mut ids = HashSet::new();
    for entry in feeds
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("feeder"))
    {
        let id = xml::required(entry, "id")?.to_owned();
        ensure!(ids.insert(id.clone()), "duplicate feeder ID {id:?}");
        values.push(FeederValues::from_node(entry)?);
    }
    Ok(values)
}

/// List all saved `<feeder>` entries from a `machine.xml` file.
pub fn feeder_values_file(machine_xml: impl AsRef<Path>) -> Result<Vec<FeederValues>> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    feeder_values_xml(&source).with_context(|| format!("reading {}", path.display()))
}

/// Add a `<feeder>` entry to `machine.xml` content without touching other markup.
pub fn add_feeder_xml(source: &str, values: &FeederValues) -> Result<String> {
    values.validate()?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    if let Some(feeds) = xml::child(machine, "feeders") {
        for entry in feeds
            .children()
            .filter(|node| node.is_element() && node.has_tag_name("feeder"))
        {
            if entry.attribute("id") == Some(values.id.as_str()) {
                bail!("duplicate feeder ID {:?}", values.id);
            }
        }
    }
    let markup = feeder_markup(values, true)?;
    let mut edits = Vec::new();
    match xml::child(machine, "feeders") {
        Some(feeds) => append_children(source, feeds, vec![markup], &mut edits)?,
        None => append_children(
            source,
            machine,
            vec![format!("<feeders>{markup}</feeders>")],
            &mut edits,
        )?,
    }
    let updated = apply_edits(source, edits)?;
    validate_machine_feeders_xml(&updated)?;
    Ok(updated)
}

/// Update an existing `<feeder>` entry in `machine.xml` content losslessly.
pub fn update_feeder_xml(source: &str, values: &FeederValues) -> Result<String> {
    values.validate()?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let feeds = xml::child(machine, "feeders").context("missing <feeders> element")?;
    let entry = find_unique_feeder(feeds, &values.id)?;
    let existing = FeederValues::from_node(entry)
        .with_context(|| format!("reading feeder {:?}", values.id))?;
    let mut edits = Vec::new();
    let mut appended = Vec::new();

    if existing.class_name != values.class_name {
        update_attribute(source, entry, "class", Some(&values.class_name), &mut edits)?;
    }
    if existing.name != values.name {
        update_attribute(source, entry, "name", values.name.as_deref(), &mut edits)?;
    }
    if existing.enabled != values.enabled {
        update_attribute(
            source,
            entry,
            "enabled",
            Some(if values.enabled { "true" } else { "false" }),
            &mut edits,
        )?;
    }
    if existing.part_id != values.part_id {
        update_attribute(
            source,
            entry,
            "part-id",
            values.part_id.as_deref(),
            &mut edits,
        )?;
    }
    if existing.feed_options != values.feed_options {
        update_attribute(
            source,
            entry,
            "feed-options",
            Some(values.feed_options.as_str()),
            &mut edits,
        )?;
    }
    let legacy_retries = node_version(entry)? == 1.0;
    if legacy_retries
        && (existing.feed_retry_count != values.feed_retry_count
            || existing.pick_retry_count != values.pick_retry_count)
    {
        // Java's 1.0 retry layout ignores the new attributes and resets the
        // pick retry count, so migrate to 1.1 when either retry value changes.
        update_attribute(source, entry, "version", Some("1.1"), &mut edits)?;
        update_attribute(
            source,
            entry,
            "feed-retry-count",
            Some(&values.feed_retry_count.to_string()),
            &mut edits,
        )?;
        update_attribute(
            source,
            entry,
            "pick-retry-count",
            Some(&values.pick_retry_count.to_string()),
            &mut edits,
        )?;
    } else {
        if existing.feed_retry_count != values.feed_retry_count {
            update_attribute(
                source,
                entry,
                "feed-retry-count",
                Some(&values.feed_retry_count.to_string()),
                &mut edits,
            )?;
        }
        if existing.pick_retry_count != values.pick_retry_count {
            update_attribute(
                source,
                entry,
                "pick-retry-count",
                Some(&values.pick_retry_count.to_string()),
                &mut edits,
            )?;
        }
    }
    if existing.feed_count != values.feed_count {
        let value = values.feed_count.map(|count| count.to_string());
        update_attribute(source, entry, "feed-count", value.as_deref(), &mut edits)?;
    }
    apply_feeder_location(
        source,
        entry,
        &existing.location,
        values.location.as_ref(),
        &mut edits,
        &mut appended,
    )?;
    apply_feeder_settings(
        source,
        entry,
        values.class_short_name(),
        &existing.settings,
        &values.settings,
        &mut edits,
        &mut appended,
    )?;
    if !appended.is_empty() {
        append_children(source, entry, appended, &mut edits)?;
    }
    let updated = apply_edits(source, edits)?;
    validate_machine_feeders_xml(&updated)?;
    Ok(updated)
}

/// Remove one `<feeder>` entry from `machine.xml` content.
pub fn remove_feeder_xml(source: &str, id: &str) -> Result<String> {
    validate_identifier("feeder", id)?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let feeds = xml::child(machine, "feeders").context("missing <feeders> element")?;
    let entry = find_unique_feeder(feeds, id)?;
    if let Some(slot) = feeds
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("feeder"))
        .find(|node| {
            node.attribute("feeder-id") == Some(id)
                && feeder_short_class(node.attribute("class").unwrap_or_default()).contains("Slot")
        })
    {
        let slot_id = slot.attribute("id").unwrap_or("?");
        bail!("cannot remove feeder {id:?}: assigned to slot {slot_id:?}");
    }
    let edits = vec![Edit {
        range: removable_line_range(source, entry),
        replacement: String::new(),
    }];
    let updated = apply_edits(source, edits)?;
    validate_machine_feeders_xml(&updated)?;
    Ok(updated)
}

/// Add a feeder to an existing `machine.xml` file and save atomically.
pub fn add_feeder(machine_xml: impl AsRef<Path>, values: &FeederValues) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated =
        add_feeder_xml(&source, values).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Update an existing feeder in `machine.xml` and save atomically.
pub fn update_feeder(machine_xml: impl AsRef<Path>, values: &FeederValues) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated = update_feeder_xml(&source, values)
        .with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Remove an existing feeder from `machine.xml` and save atomically.
pub fn remove_feeder(machine_xml: impl AsRef<Path>, id: &str) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated =
        remove_feeder_xml(&source, id).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

fn find_unique_feeder<'a, 'input>(
    feeds: Element<'a, 'input>,
    id: &str,
) -> Result<Element<'a, 'input>> {
    let matches = feeds
        .children()
        .filter(|node| {
            node.is_element() && node.has_tag_name("feeder") && node.attribute("id") == Some(id)
        })
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [] => bail!("unknown feeder {id:?}"),
        [entry] => Ok(*entry),
        _ => bail!("duplicate feeder ID {id:?}"),
    }
}

fn node_version(node: Element<'_, '_>) -> Result<f64> {
    let version = node
        .attribute("version")
        .map(|raw| {
            raw.trim()
                .parse::<f64>()
                .with_context(|| format!("invalid feeder version {raw:?}"))
        })
        .transpose()?
        .unwrap_or(1.0);
    ensure!(version.is_finite(), "feeder version must be finite");
    Ok(version)
}

fn apply_feeder_location(
    source: &str,
    entry: Element<'_, '_>,
    existing: &Option<FeederLocation>,
    values: Option<&FeederLocation>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    if existing == &values.copied() {
        return Ok(());
    }
    if let Some(location) = values {
        location.validate()?;
    }
    let node = entry
        .children()
        .find(|node| node.is_element() && node.has_tag_name("location"));
    match (node, values) {
        (Some(node), Some(location)) => {
            if let Some(old) = existing {
                if old.units != location.units {
                    update_attribute(
                        source,
                        node,
                        "units",
                        Some(units_name(location.units)),
                        edits,
                    )?;
                }
                for (name, old_value, new_value) in [
                    ("x", old.x, location.x),
                    ("y", old.y, location.y),
                    ("z", old.z, location.z),
                    ("rotation", old.rotation, location.rotation),
                ] {
                    if old_value != new_value {
                        update_attribute(
                            source,
                            node,
                            name,
                            Some(&format_number(new_value)),
                            edits,
                        )?;
                    }
                }
            }
        }
        (Some(node), None) => edits.push(Edit {
            range: removable_line_range(source, node),
            replacement: String::new(),
        }),
        (None, Some(location)) => appended.push(feeder_location_markup("location", location)?),
        (None, None) => {}
    }
    Ok(())
}

fn feeder_location_markup(name: &str, location: &FeederLocation) -> Result<String> {
    location.validate()?;
    Ok(format!(
        "<{name} units=\"{}\" x=\"{}\" y=\"{}\" z=\"{}\" rotation=\"{}\"/>",
        units_name(location.units),
        format_number(location.x),
        format_number(location.y),
        format_number(location.z),
        format_number(location.rotation)
    ))
}

fn apply_feeder_settings(
    source: &str,
    entry: Element<'_, '_>,
    class_short: &str,
    existing: &FeederSettings,
    values: &FeederSettings,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    apply_optional_bool_attr(
        source,
        entry,
        "vision-enabled",
        &existing.vision_enabled,
        &values.vision_enabled,
        edits,
    )?;
    apply_optional_string_attr(
        source,
        entry,
        "actuator-name",
        &existing.actuator_name,
        &values.actuator_name,
        edits,
    )?;
    apply_optional_f64_attr(
        source,
        entry,
        "actuator-value",
        &existing.actuator_value,
        &values.actuator_value,
        edits,
    )?;
    apply_optional_string_attr(
        source,
        entry,
        "post-pick-actuator-name",
        &existing.post_pick_actuator_name,
        &values.post_pick_actuator_name,
        edits,
    )?;
    apply_optional_f64_attr(
        source,
        entry,
        "post-pick-actuator-value",
        &existing.post_pick_actuator_value,
        &values.post_pick_actuator_value,
        edits,
    )?;
    apply_optional_bool_attr(
        source,
        entry,
        "move-before-feed",
        &existing.move_before_feed,
        &values.move_before_feed,
        edits,
    )?;
    apply_optional_bool_attr(
        source,
        entry,
        "recycle-support",
        &existing.recycle_support,
        &values.recycle_support,
        edits,
    )?;
    apply_optional_string_attr(
        source,
        entry,
        "tape-type",
        &existing.tape_type,
        &values.tape_type,
        edits,
    )?;
    apply_length_child(
        source,
        entry,
        "part-pitch",
        &existing.part_pitch,
        &values.part_pitch,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "tape-width",
        &existing.tape_width,
        &values.tape_width,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "feed-pitch",
        &existing.feed_pitch,
        &values.feed_pitch,
        edits,
        appended,
    )?;
    apply_optional_u64_attr(
        source,
        entry,
        "feed-multiplier",
        &existing.feed_multiplier,
        &values.feed_multiplier,
        edits,
    )?;
    apply_optional_string_attr(
        source,
        entry,
        "address",
        &existing.address,
        &values.address,
        edits,
    )?;
    apply_optional_i32_attr(
        source,
        entry,
        "pitch",
        &existing.pitch,
        &values.pitch,
        edits,
    )?;
    apply_optional_string_attr(
        source,
        entry,
        "cover-type",
        &existing.cover_type,
        &values.cover_type,
        edits,
    )?;
    apply_optional_string_attr(
        source,
        entry,
        "cover-actuation",
        &existing.cover_actuation,
        &values.cover_actuation,
        edits,
    )?;
    apply_optional_i32_attr(
        source,
        entry,
        "pocket-count",
        &existing.pocket_count,
        &values.pocket_count,
        edits,
    )?;
    apply_optional_i32_attr(
        source,
        entry,
        "first-pocket",
        &existing.first_pocket,
        &values.first_pocket,
        edits,
    )?;
    apply_optional_i32_attr(
        source,
        entry,
        "last-pocket",
        &existing.last_pocket,
        &values.last_pocket,
        edits,
    )?;
    apply_length_child(
        source,
        entry,
        "pocket-pitch",
        &existing.pocket_pitch,
        &values.pocket_pitch,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "pocket-size",
        &existing.pocket_size,
        &values.pocket_size,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "feeder-extent",
        &existing.feeder_extent,
        &values.feeder_extent,
        edits,
        appended,
    )?;
    let (x_attr, y_attr) = if class_short == "ReferenceRotatedTrayFeeder" {
        ("tray-count-cols", "tray-count-rows")
    } else {
        ("tray-count-x", "tray-count-y")
    };
    apply_optional_i32_attr(
        source,
        entry,
        x_attr,
        &existing.tray_count_x,
        &values.tray_count_x,
        edits,
    )?;
    apply_optional_i32_attr(
        source,
        entry,
        y_attr,
        &existing.tray_count_y,
        &values.tray_count_y,
        edits,
    )?;
    apply_optional_string_attr(
        source,
        entry,
        "peel-off-actuator-name",
        &existing.peel_off_actuator_name,
        &values.peel_off_actuator_name,
        edits,
    )?;
    apply_vision_element(
        source,
        entry,
        VisionEdit {
            existing_enabled: &existing.drag_vision_enabled,
            values_enabled: &values.drag_vision_enabled,
            existing_template: &existing.vision_template_image_name,
            values_template: &values.vision_template_image_name,
        },
        edits,
        appended,
    )?;
    apply_optional_text_number_child(
        source,
        entry,
        "feed-speed",
        &existing.feed_speed,
        &values.feed_speed,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "backoff-distance",
        &existing.backoff_distance,
        &values.backoff_distance,
        edits,
        appended,
    )?;
    for (name, existing, values) in [
        (
            "feed-start-location",
            existing.feed_start_location,
            values.feed_start_location,
        ),
        (
            "feed-end-location",
            existing.feed_end_location,
            values.feed_end_location,
        ),
        (
            "feed-mid-1-location",
            existing.feed_mid1_location,
            values.feed_mid1_location,
        ),
        (
            "feed-mid-2-location",
            existing.feed_mid2_location,
            values.feed_mid2_location,
        ),
        (
            "feed-mid-3-location",
            existing.feed_mid3_location,
            values.feed_mid3_location,
        ),
        (
            "hole-1-location",
            existing.hole1_location,
            values.hole1_location,
        ),
        (
            "hole-2-location",
            existing.hole2_location,
            values.hole2_location,
        ),
        (
            "reference-hole-location",
            existing.reference_hole_location,
            values.reference_hole_location,
        ),
        (
            "last-hole-location",
            existing.last_hole_location,
            values.last_hole_location,
        ),
        (
            "fiducial-1-location",
            existing.fiducial1_location,
            values.fiducial1_location,
        ),
        (
            "fiducial-2-location",
            existing.fiducial2_location,
            values.fiducial2_location,
        ),
        (
            "fiducial-3-location",
            existing.fiducial3_location,
            values.fiducial3_location,
        ),
        ("offsets", existing.tray_offsets, values.tray_offsets),
        ("offset", existing.photon_offset, values.photon_offset),
        ("way1", existing.way1_location, values.way1_location),
        ("way2", existing.way2_location, values.way2_location),
        ("way3", existing.way3_location, values.way3_location),
    ] {
        apply_optional_location_child(source, entry, name, &existing, &values, edits, appended)?;
    }
    apply_length_child(
        source,
        entry,
        "reference-hole-to-part-linear",
        &existing.reference_hole_to_part_linear,
        &values.reference_hole_to_part_linear,
        edits,
        appended,
    )?;
    apply_optional_u64_attr(
        source,
        entry,
        "max-feed-count",
        &existing.max_feed_count,
        &values.max_feed_count,
        edits,
    )?;
    apply_length_child(
        source,
        entry,
        "extrapolation-distance",
        &existing.extrapolation_distance,
        &values.extrapolation_distance,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "parallax-diameter",
        &existing.parallax_diameter,
        &values.parallax_diameter,
        edits,
        appended,
    )?;
    apply_optional_text_number_child(
        source,
        entry,
        "parallax-angle",
        &existing.parallax_angle,
        &values.parallax_angle,
        edits,
        appended,
    )?;
    apply_optional_alias_bool_attr(
        source,
        entry,
        &["standard-eia-481", "standard-eia481"],
        "standard-eia-481",
        &existing.standard_eia_481,
        &values.standard_eia_481,
        edits,
    )?;
    apply_length_child(
        source,
        entry,
        "tape-length",
        &existing.tape_length,
        &values.tape_length,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "pocket-centerline",
        &existing.pocket_centerline,
        &values.pocket_centerline,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "sprocket-pitch",
        &existing.sprocket_pitch,
        &values.sprocket_pitch,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "edge-open-distance",
        &existing.edge_open_distance,
        &values.edge_open_distance,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "edge-closed-distance",
        &existing.edge_closed_distance,
        &values.edge_closed_distance,
        edits,
        appended,
    )?;
    apply_length_child(
        source,
        entry,
        "push-z-offset",
        &existing.push_z_offset,
        &values.push_z_offset,
        edits,
        appended,
    )?;
    apply_optional_f64_attr(
        source,
        entry,
        "push-speed",
        &existing.push_speed,
        &values.push_speed,
        edits,
    )?;
    apply_optional_string_attr(
        source,
        entry,
        "calibration-trigger",
        &existing.calibration_trigger,
        &values.calibration_trigger,
        edits,
    )?;
    apply_optional_i32_attr(
        source,
        entry,
        "feeder-no",
        &existing.feeder_no,
        &values.feeder_no,
        edits,
    )?;
    apply_optional_i32_attr(
        source,
        entry,
        "feeders-total",
        &existing.feeders_total,
        &values.feeders_total,
        edits,
    )?;
    apply_optional_string_attr(
        source,
        entry,
        "feeder-group-name",
        &existing.feeder_group_name,
        &values.feeder_group_name,
        edits,
    )?;
    apply_optional_bool_attr(
        source,
        entry,
        "normalize",
        &existing.normalize,
        &values.normalize,
        edits,
    )?;
    apply_optional_f64_attr(
        source,
        entry,
        "component-rotation-in-tray",
        &existing.component_rotation_in_tray,
        &values.component_rotation_in_tray,
        edits,
    )?;
    apply_optional_alias_string_attr(
        source,
        entry,
        &["hardware-id", "hardwareId"],
        "hardware-id",
        &existing.photon_hardware_id,
        &values.photon_hardware_id,
        edits,
    )?;
    apply_optional_alias_i32_attr(
        source,
        entry,
        &["part-pitch", "partPitch"],
        "part-pitch",
        &existing.photon_part_pitch,
        &values.photon_part_pitch,
        edits,
    )?;
    apply_optional_text_bool_child_or_attr(
        source,
        entry,
        BoolElementEdit {
            child_names: &["move-while-feeding", "moveWhileFeeding"],
            attr_names: &["move-while-feeding", "moveWhileFeeding"],
            canonical: "move-while-feeding",
            existing: &existing.move_while_feeding,
            values: &values.move_while_feeding,
        },
        edits,
        appended,
    )?;
    apply_optional_alias_string_attr(
        source,
        entry,
        &["drop-box-id", "dropBoxId"],
        "drop-box-id",
        &existing.heap_drop_box_id,
        &values.heap_drop_box_id,
        edits,
    )?;
    apply_optional_alias_f64_attr(
        source,
        entry,
        &["box-depth", "boxDepth"],
        "box-depth",
        &existing.heap_box_depth,
        &values.heap_box_depth,
        edits,
    )?;
    apply_optional_alias_f64_attr(
        source,
        entry,
        &["last-feed-depth", "lastFeedDepth"],
        "last-feed-depth",
        &existing.heap_last_feed_depth,
        &values.heap_last_feed_depth,
        edits,
    )?;
    apply_optional_alias_i32_attr(
        source,
        entry,
        &["required-vacuum-difference", "requiredVacuumDifference"],
        "required-vacuum-difference",
        &existing.heap_required_vacuum_difference,
        &values.heap_required_vacuum_difference,
        edits,
    )?;
    apply_optional_alias_i32_attr(
        source,
        entry,
        &[
            "throw-away-drop-box-content-after-failed-feeds",
            "throwAwayDropBoxContentAfterFailedFeeds",
        ],
        "throw-away-drop-box-content-after-failed-feeds",
        &existing.heap_throw_away_failed_feeds,
        &values.heap_throw_away_failed_feeds,
        edits,
    )?;
    apply_optional_text_bool_child_or_attr(
        source,
        entry,
        BoolElementEdit {
            child_names: &["poke-for-parts", "pokeForParts"],
            attr_names: &["poke-for-parts", "pokeForParts"],
            canonical: "poke-for-parts",
            existing: &existing.heap_poke_for_parts,
            values: &values.heap_poke_for_parts,
        },
        edits,
        appended,
    )?;
    Ok(())
}

fn apply_optional_string_attr(
    source: &str,
    entry: Element<'_, '_>,
    name: &str,
    existing: &Option<String>,
    values: &Option<String>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing != values {
        update_attribute(source, entry, name, values.as_deref(), edits)?;
    }
    Ok(())
}

fn apply_optional_bool_attr(
    source: &str,
    entry: Element<'_, '_>,
    name: &str,
    existing: &Option<bool>,
    values: &Option<bool>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let value = values.map(|value| if value { "true" } else { "false" });
    update_attribute(source, entry, name, value, edits)
}

fn apply_optional_f64_attr(
    source: &str,
    entry: Element<'_, '_>,
    name: &str,
    existing: &Option<f64>,
    values: &Option<f64>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let value = values.map(format_number);
    update_attribute(source, entry, name, value.as_deref(), edits)
}

fn apply_optional_u64_attr(
    source: &str,
    entry: Element<'_, '_>,
    name: &str,
    existing: &Option<u64>,
    values: &Option<u64>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let value = values.map(|value| value.to_string());
    update_attribute(source, entry, name, value.as_deref(), edits)
}

fn apply_optional_i32_attr(
    source: &str,
    entry: Element<'_, '_>,
    name: &str,
    existing: &Option<i32>,
    values: &Option<i32>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let value = values.map(|value| value.to_string());
    update_attribute(source, entry, name, value.as_deref(), edits)
}

fn apply_length_child(
    source: &str,
    entry: Element<'_, '_>,
    name: &str,
    existing: &Option<Length>,
    values: &Option<Length>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    if let Some(length) = values {
        ensure!(length.units().is_some(), "feeder {name} requires units");
        ensure!(
            length.value().is_finite() && length.value() >= 0.0,
            "feeder {name} must be a finite non-negative length"
        );
    }
    let node = xml::child(entry, name);
    match (node, existing, values) {
        (Some(node), Some(old), Some(new)) => {
            let old_units = old.units().context("existing length requires units")?;
            let new_units = new.units().context("new length requires units")?;
            if old_units != new_units {
                update_attribute(source, node, "units", Some(units_name(new_units)), edits)?;
            }
            if old.value() != new.value() {
                update_attribute(
                    source,
                    node,
                    "value",
                    Some(&format_number(new.value())),
                    edits,
                )?;
            }
        }
        (Some(node), _, None) => edits.push(Edit {
            range: removable_line_range(source, node),
            replacement: String::new(),
        }),
        (None, _, Some(new)) => appended.push(length_markup(name, *new)?),
        _ => {}
    }
    Ok(())
}

fn apply_optional_location_child(
    source: &str,
    entry: Element<'_, '_>,
    name: &str,
    existing: &Option<FeederLocation>,
    values: &Option<FeederLocation>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    if let Some(location) = values {
        location.validate()?;
    }
    let node = xml::child(entry, name);
    match (node, existing, values) {
        (Some(node), Some(old), Some(new)) => {
            if old.units != new.units {
                update_attribute(source, node, "units", Some(units_name(new.units)), edits)?;
            }
            for (attribute, old_value, new_value) in [
                ("x", old.x, new.x),
                ("y", old.y, new.y),
                ("z", old.z, new.z),
                ("rotation", old.rotation, new.rotation),
            ] {
                if old_value != new_value {
                    update_attribute(
                        source,
                        node,
                        attribute,
                        Some(&format_number(new_value)),
                        edits,
                    )?;
                }
            }
        }
        (Some(node), _, None) => edits.push(Edit {
            range: removable_line_range(source, node),
            replacement: String::new(),
        }),
        (None, _, Some(new)) => appended.push(feeder_location_markup(name, new)?),
        _ => {}
    }
    Ok(())
}

fn apply_optional_text_number_child(
    source: &str,
    entry: Element<'_, '_>,
    name: &str,
    existing: &Option<f64>,
    values: &Option<f64>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    if let Some(value) = values {
        ensure!(value.is_finite(), "feeder {name} must be finite");
    }
    if let Some(node) = xml::child(entry, name) {
        if let Some(value) = values {
            replace_range(
                node.range(),
                format!("<{name}>{}</{name}>", format_number(*value)),
                edits,
            );
        } else {
            edits.push(Edit {
                range: removable_line_range(source, node),
                replacement: String::new(),
            });
        }
    } else if entry.attribute_node(name).is_some() {
        let value = values.map(format_number);
        update_attribute(source, entry, name, value.as_deref(), edits)?;
    } else if let Some(value) = values {
        appended.push(format!("<{name}>{}</{name}>", format_number(*value)));
    }
    Ok(())
}

struct VisionEdit<'a> {
    existing_enabled: &'a Option<bool>,
    values_enabled: &'a Option<bool>,
    existing_template: &'a Option<String>,
    values_template: &'a Option<String>,
}

fn apply_vision_element(
    source: &str,
    entry: Element<'_, '_>,
    edit: VisionEdit<'_>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    let VisionEdit {
        existing_enabled,
        values_enabled,
        existing_template,
        values_template,
    } = edit;
    if existing_enabled == values_enabled && existing_template == values_template {
        return Ok(());
    }
    if let Some(node) = xml::child(entry, "vision") {
        if existing_enabled != values_enabled {
            let value = values_enabled.map(|value| if value { "true" } else { "false" });
            update_attribute(source, node, "enabled", value, edits)?;
        }
        if existing_template != values_template {
            let attribute = if node.attribute_node("template-image-name").is_some() {
                "template-image-name"
            } else if node.attribute_node("templateImageName").is_some() {
                "templateImageName"
            } else {
                "template-image-name"
            };
            update_attribute(source, node, attribute, values_template.as_deref(), edits)?;
        }
    } else if values_enabled.is_some() || values_template.is_some() {
        let mut markup = String::from("<vision");
        if let Some(enabled) = values_enabled {
            markup.push_str(&format!(" enabled=\"{enabled}\""));
        }
        if let Some(template) = values_template {
            markup.push_str(&format!(
                " template-image-name=\"{}\"",
                escape_xml_attribute(template)?
            ));
        }
        markup.push_str("/>");
        appended.push(markup);
    }
    Ok(())
}

struct BoolElementEdit<'a> {
    child_names: &'a [&'a str],
    attr_names: &'a [&'a str],
    canonical: &'a str,
    existing: &'a Option<bool>,
    values: &'a Option<bool>,
}

fn apply_optional_text_bool_child_or_attr(
    source: &str,
    entry: Element<'_, '_>,
    edit: BoolElementEdit<'_>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    let BoolElementEdit {
        child_names,
        attr_names,
        canonical,
        existing,
        values,
    } = edit;
    if existing == values {
        return Ok(());
    }
    if let Some(node) = child_names.iter().find_map(|name| xml::child(entry, name)) {
        let name = node.tag_name().name().to_owned();
        if let Some(value) = values {
            replace_range(node.range(), format!("<{name}>{value}</{name}>"), edits);
        } else {
            edits.push(Edit {
                range: removable_line_range(source, node),
                replacement: String::new(),
            });
        }
    } else if let Some(attribute) = attr_names
        .iter()
        .find(|name| entry.attribute_node(**name).is_some())
    {
        let value = values.map(|value| value.to_string());
        update_attribute(source, entry, attribute, value.as_deref(), edits)?;
    } else if let Some(value) = values {
        appended.push(format!("<{canonical}>{value}</{canonical}>"));
    }
    Ok(())
}

fn apply_optional_alias_string_attr(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<String>,
    values: &Option<String>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let attribute = names
        .iter()
        .find(|name| entry.attribute_node(**name).is_some())
        .copied()
        .unwrap_or(canonical);
    update_attribute(source, entry, attribute, values.as_deref(), edits)
}

fn apply_optional_alias_bool_attr(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<bool>,
    values: &Option<bool>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let attribute = names
        .iter()
        .find(|name| entry.attribute_node(**name).is_some())
        .copied()
        .unwrap_or(canonical);
    let value = values.map(|value| if value { "true" } else { "false" });
    update_attribute(source, entry, attribute, value, edits)
}

fn apply_optional_alias_f64_attr(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<f64>,
    values: &Option<f64>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let attribute = names
        .iter()
        .find(|name| entry.attribute_node(**name).is_some())
        .copied()
        .unwrap_or(canonical);
    let value = values.map(format_number);
    update_attribute(source, entry, attribute, value.as_deref(), edits)
}

fn apply_optional_alias_i32_attr(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<i32>,
    values: &Option<i32>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let attribute = names
        .iter()
        .find(|name| entry.attribute_node(**name).is_some())
        .copied()
        .unwrap_or(canonical);
    let value = values.map(|value| value.to_string());
    update_attribute(source, entry, attribute, value.as_deref(), edits)
}

fn length_markup(name: &str, length: Length) -> Result<String> {
    let units = length.units().context("feeder length requires units")?;
    Ok(format!(
        "<{name} value=\"{}\" units=\"{}\"/>",
        format_number(length.value()),
        units_name(units)
    ))
}

fn feeder_markup(values: &FeederValues, adding: bool) -> Result<String> {
    let mut markup = format!(
        "<feeder class=\"{}\" version=\"1.1\" id=\"{}\"",
        escape_xml_attribute(&values.class_name)?,
        escape_xml_attribute(&values.id)?
    );
    if let Some(name) = &values.name {
        markup.push_str(&format!(" name=\"{}\"", escape_xml_attribute(name)?));
    }
    markup.push_str(if values.enabled {
        " enabled=\"true\""
    } else {
        " enabled=\"false\""
    });
    if let Some(part_id) = &values.part_id {
        markup.push_str(&format!(" part-id=\"{}\"", escape_xml_attribute(part_id)?));
    }
    markup.push_str(&format!(
        " feed-retry-count=\"{}\" pick-retry-count=\"{}\" feed-options=\"{}\"",
        values.feed_retry_count,
        values.pick_retry_count,
        values.feed_options.as_str()
    ));
    if let Some(count) = values.feed_count {
        markup.push_str(&format!(" feed-count=\"{count}\""));
    }
    let settings = &values.settings;
    if let Some(value) = settings.vision_enabled {
        markup.push_str(&format!(" vision-enabled=\"{value}\""));
    }
    for (name, value) in [
        ("actuator-name", settings.actuator_name.as_deref()),
        (
            "post-pick-actuator-name",
            settings.post_pick_actuator_name.as_deref(),
        ),
        (
            "peel-off-actuator-name",
            settings.peel_off_actuator_name.as_deref(),
        ),
        ("tape-type", settings.tape_type.as_deref()),
        ("address", settings.address.as_deref()),
        ("cover-type", settings.cover_type.as_deref()),
        ("cover-actuation", settings.cover_actuation.as_deref()),
        (
            "calibration-trigger",
            settings.calibration_trigger.as_deref(),
        ),
        ("feeder-group-name", settings.feeder_group_name.as_deref()),
        ("hardwareId", settings.photon_hardware_id.as_deref()),
        ("drop-box-id", settings.heap_drop_box_id.as_deref()),
    ] {
        if let Some(value) = value {
            markup.push_str(&format!(" {name}=\"{}\"", escape_xml_attribute(value)?));
        }
    }
    if let Some(value) = settings.actuator_value {
        markup.push_str(&format!(" actuator-value=\"{}\"", format_number(value)));
    }
    if let Some(value) = settings.post_pick_actuator_value {
        markup.push_str(&format!(
            " post-pick-actuator-value=\"{}\"",
            format_number(value)
        ));
    }
    if let Some(value) = settings.move_before_feed {
        markup.push_str(&format!(" move-before-feed=\"{value}\""));
    }
    if let Some(value) = settings.recycle_support {
        markup.push_str(&format!(" recycle-support=\"{value}\""));
    }
    if let Some(value) = settings.feed_multiplier {
        markup.push_str(&format!(" feed-multiplier=\"{value}\""));
    }
    if let Some(value) = settings.pitch {
        markup.push_str(&format!(" pitch=\"{value}\""));
    }
    if let Some(value) = settings.pocket_count {
        markup.push_str(&format!(" pocket-count=\"{value}\""));
    }
    if let Some(value) = settings.first_pocket {
        markup.push_str(&format!(" first-pocket=\"{value}\""));
    }
    if let Some(value) = settings.last_pocket {
        markup.push_str(&format!(" last-pocket=\"{value}\""));
    }
    if let Some(value) = settings.max_feed_count {
        markup.push_str(&format!(" max-feed-count=\"{value}\""));
    }
    if let Some(value) = settings.standard_eia_481 {
        markup.push_str(&format!(" standard-eia-481=\"{value}\""));
    }
    if let Some(value) = settings.push_speed {
        markup.push_str(&format!(" push-speed=\"{}\"", format_number(value)));
    }
    if let Some(value) = settings.feeder_no {
        markup.push_str(&format!(" feeder-no=\"{value}\""));
    }
    if let Some(value) = settings.feeders_total {
        markup.push_str(&format!(" feeders-total=\"{value}\""));
    }
    if let Some(value) = settings.normalize {
        markup.push_str(&format!(" normalize=\"{value}\""));
    }
    if let Some(value) = settings.component_rotation_in_tray {
        markup.push_str(&format!(
            " component-rotation-in-tray=\"{}\"",
            format_number(value)
        ));
    }
    if let Some(value) = settings.photon_part_pitch {
        markup.push_str(&format!(" partPitch=\"{value}\""));
    }
    if let Some(value) = settings.move_while_feeding {
        markup.push_str(&format!(" moveWhileFeeding=\"{value}\""));
    }
    if let Some(value) = settings.heap_box_depth {
        markup.push_str(&format!(" box-depth=\"{}\"", format_number(value)));
    }
    if let Some(value) = settings.heap_last_feed_depth {
        markup.push_str(&format!(" last-feed-depth=\"{}\"", format_number(value)));
    }
    if let Some(value) = settings.heap_required_vacuum_difference {
        markup.push_str(&format!(" required-vacuum-difference=\"{value}\""));
    }
    if let Some(value) = settings.heap_throw_away_failed_feeds {
        markup.push_str(&format!(
            " throw-away-drop-box-content-after-failed-feeds=\"{value}\""
        ));
    }
    let (x_attr, y_attr) = if values.class_short_name() == "ReferenceRotatedTrayFeeder" {
        ("tray-count-cols", "tray-count-rows")
    } else {
        ("tray-count-x", "tray-count-y")
    };
    if let Some(value) = settings.tray_count_x {
        markup.push_str(&format!(" {x_attr}=\"{value}\""));
    }
    if let Some(value) = settings.tray_count_y {
        markup.push_str(&format!(" {y_attr}=\"{value}\""));
    }
    let mut children = Vec::new();
    if let Some(location) = &values.location {
        children.push(feeder_location_markup("location", location)?);
    }
    for (name, location) in [
        ("hole-1-location", settings.hole1_location),
        ("hole-2-location", settings.hole2_location),
        ("feed-start-location", settings.feed_start_location),
        ("feed-mid-1-location", settings.feed_mid1_location),
        ("feed-mid-2-location", settings.feed_mid2_location),
        ("feed-mid-3-location", settings.feed_mid3_location),
        ("feed-end-location", settings.feed_end_location),
        ("reference-hole-location", settings.reference_hole_location),
        ("last-hole-location", settings.last_hole_location),
        ("fiducial-1-location", settings.fiducial1_location),
        ("fiducial-2-location", settings.fiducial2_location),
        ("fiducial-3-location", settings.fiducial3_location),
        ("offsets", settings.tray_offsets),
        ("offset", settings.photon_offset),
        ("way1", settings.way1_location),
        ("way2", settings.way2_location),
        ("way3", settings.way3_location),
    ] {
        if let Some(location) = location {
            children.push(feeder_location_markup(name, &location)?);
        }
    }
    if adding
        && values.class_short_name() == "ReferenceStripFeeder"
        && settings.reference_hole_location.is_none()
        && settings.last_hole_location.is_none()
    {
        // A new enabled strip must have two distinct sprocket holes so the
        // saved model can load before the user adjusts tape geometry elsewhere.
        let base = values.location.unwrap_or(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            rotation: 0.0,
        });
        let (sin, cos) = base.rotation.to_radians().sin_cos();
        let dx = 4.0 * -sin;
        let dy = -4.0 * cos;
        children.push(feeder_location_markup(
            "reference-hole-location",
            &FeederLocation {
                rotation: 0.0,
                ..base
            },
        )?);
        children.push(feeder_location_markup(
            "last-hole-location",
            &FeederLocation {
                x: base.x + dx,
                y: base.y + dy,
                rotation: 0.0,
                ..base
            },
        )?);
    }
    for (name, length) in [
        ("part-pitch", settings.part_pitch),
        ("tape-width", settings.tape_width),
        ("feed-pitch", settings.feed_pitch),
        ("pocket-pitch", settings.pocket_pitch),
        ("pocket-size", settings.pocket_size),
        ("feeder-extent", settings.feeder_extent),
        ("backoff-distance", settings.backoff_distance),
        (
            "reference-hole-to-part-linear",
            settings.reference_hole_to_part_linear,
        ),
        ("extrapolation-distance", settings.extrapolation_distance),
        ("parallax-diameter", settings.parallax_diameter),
        ("tape-length", settings.tape_length),
        ("pocket-centerline", settings.pocket_centerline),
        ("sprocket-pitch", settings.sprocket_pitch),
        ("edge-open-distance", settings.edge_open_distance),
        ("edge-closed-distance", settings.edge_closed_distance),
        ("push-z-offset", settings.push_z_offset),
    ] {
        if let Some(length) = length {
            children.push(length_markup(name, length)?);
        }
    }
    if let Some(value) = settings.feed_speed {
        children.push(format!("<feed-speed>{}</feed-speed>", format_number(value)));
    }
    if let Some(value) = settings.parallax_angle {
        children.push(format!(
            "<parallax-angle>{}</parallax-angle>",
            format_number(value)
        ));
    }
    if settings.drag_vision_enabled.is_some() || settings.vision_template_image_name.is_some() {
        let mut vision = String::from("<vision");
        if let Some(enabled) = settings.drag_vision_enabled {
            vision.push_str(&format!(" enabled=\"{enabled}\""));
        }
        if let Some(template) = &settings.vision_template_image_name {
            vision.push_str(&format!(
                " template-image-name=\"{}\"",
                escape_xml_attribute(template)?
            ));
        }
        vision.push_str("/>");
        children.push(vision);
    }
    if let Some(value) = settings.heap_poke_for_parts {
        children.push(format!("<poke-for-parts>{value}</poke-for-parts>"));
    }
    if children.is_empty() {
        markup.push_str("/>");
    } else {
        markup.push('>');
        markup.push_str(&children.concat());
        markup.push_str("</feeder>");
    }
    Ok(markup)
}

fn validate_machine_feeders_xml(source: &str) -> Result<()> {
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let Some(feeds) = xml::child(machine, "feeders") else {
        return Ok(());
    };
    let mut ids = HashSet::new();
    for entry in feeds
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("feeder"))
    {
        let id = xml::required(entry, "id")?.to_owned();
        ensure!(ids.insert(id.clone()), "duplicate feeder ID {id:?}");
        let enabled = xml::bool_attr(entry, "enabled", false)
            .with_context(|| format!("feeder {id} enabled"))?;
        let class = entry.attribute("class").unwrap_or_default();
        let slot = matches!(
            feeder_short_class(class),
            "ReferenceSlotAutoFeeder" | "SlotSchultzFeeder"
        );
        if enabled
            && !slot
            && entry
                .attribute("part-id")
                .is_some_and(|part| !part.is_empty())
        {
            crate::feeder::Feeder::parse(entry, &id)
                .with_context(|| format!("reading feeder {id}"))?;
        }
    }
    Ok(())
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

// ---------------------------------------------------------------------------
// Motion control configuration (drivers, actuators, signalers)
// ---------------------------------------------------------------------------

/// Unit-aware location used by driver and actuator configuration edits.
pub type MotionLocation = FeederLocation;

/// One editable G-code `<command>` entry of a driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverCommandEdit {
    pub command_type: String,
    pub head_mountable_id: Option<String>,
    pub lines: Vec<String>,
}

/// User-editable fields of one `<driver>` entry in `machine.xml`.
///
/// `None` means the attribute or child element is absent. Parsed values keep
/// exactly what was saved so an edit that changes one field leaves unrelated
/// attributes, comments and legacy markup byte-identical.
#[derive(Clone, Debug, PartialEq)]
pub struct DriverValues {
    pub id: String,
    pub name: Option<String>,
    pub class_name: String,
    pub motion_control_type: Option<String>,
    pub communications: Option<String>,
    pub connection_keep_alive: Option<bool>,
    pub sync_initial_location: Option<bool>,
    pub allow_unhomed_motion: Option<bool>,
    pub units: Option<LengthUnit>,
    pub max_feed_rate: Option<f64>,
    pub backlash_offset_x: Option<f64>,
    pub backlash_offset_y: Option<f64>,
    pub backlash_offset_z: Option<f64>,
    pub backlash_offset_r: Option<f64>,
    pub non_squareness_factor: Option<f64>,
    pub backlash_feed_rate_factor: Option<f64>,
    pub timeout_milliseconds: Option<i32>,
    pub connect_wait_time_milliseconds: Option<i32>,
    pub dollar_wait_time_milliseconds: Option<i32>,
    pub visual_homing_enabled: Option<bool>,
    pub backslash_escaped_characters_enabled: Option<bool>,
    pub remove_comments: Option<bool>,
    pub compress_gcode: Option<bool>,
    pub compression_excludes: Option<String>,
    pub logging_gcode: Option<bool>,
    pub supporting_pre_move: Option<bool>,
    pub using_letter_variables: Option<bool>,
    pub infinity_timeout_milliseconds: Option<i32>,
    pub homing_fiducial_location: Option<MotionLocation>,
    pub feed_rate_mm_per_minute: Option<f64>,
    pub send_on_change_feed_rate: Option<bool>,
    pub send_on_change_acceleration: Option<bool>,
    pub send_on_change_jerk: Option<bool>,
    /// Read-only combined firmware diagnostics, matching Java
    /// `GcodeDriver.getFirmwareConfiguration()`.
    pub firmware_configuration: Option<String>,
    pub serial_port_name: Option<String>,
    pub serial_baud: Option<u32>,
    pub serial_flow_control: Option<String>,
    pub serial_data_bits: Option<String>,
    pub serial_stop_bits: Option<String>,
    pub serial_parity: Option<String>,
    pub serial_set_dtr: Option<bool>,
    pub serial_set_rts: Option<bool>,
    pub serial_line_ending: Option<String>,
    pub tcp_ip_address: Option<String>,
    pub tcp_port: Option<u16>,
    pub tcp_line_ending: Option<String>,
    pub simulated_line_ending: Option<String>,
    pub writer_polling_interval: Option<i64>,
    pub writer_queue_timeout: Option<i64>,
    pub max_commands_queued: Option<i32>,
    pub confirmation_flow_control: Option<bool>,
    pub reported_location_confirmation: Option<bool>,
    pub interpolation_max_steps: Option<i32>,
    pub interpolation_jerk_steps: Option<i32>,
    pub interpolation_time_step: Option<f64>,
    pub interpolation_min_step: Option<i32>,
    pub junction_deviation: Option<Length>,
    pub commands: Vec<DriverCommandEdit>,
}

impl DriverValues {
    /// Build a new driver with sensible defaults for the selected class.
    pub fn default_for_class(id: impl Into<String>, class_name: &str) -> Self {
        let class_name = canonical_driver_class(class_name.trim());
        let short = motion_short_class(&class_name).to_owned();
        let mut values = Self {
            id: id.into(),
            name: None,
            class_name,
            motion_control_type: None,
            communications: None,
            connection_keep_alive: None,
            sync_initial_location: None,
            allow_unhomed_motion: None,
            units: None,
            max_feed_rate: None,
            backlash_offset_x: None,
            backlash_offset_y: None,
            backlash_offset_z: None,
            backlash_offset_r: None,
            non_squareness_factor: None,
            backlash_feed_rate_factor: None,
            timeout_milliseconds: None,
            connect_wait_time_milliseconds: None,
            dollar_wait_time_milliseconds: None,
            visual_homing_enabled: None,
            backslash_escaped_characters_enabled: None,
            remove_comments: None,
            compress_gcode: None,
            compression_excludes: None,
            logging_gcode: None,
            supporting_pre_move: None,
            using_letter_variables: None,
            infinity_timeout_milliseconds: None,
            homing_fiducial_location: None,
            feed_rate_mm_per_minute: None,
            send_on_change_feed_rate: None,
            send_on_change_acceleration: None,
            send_on_change_jerk: None,
            firmware_configuration: None,
            serial_port_name: None,
            serial_baud: None,
            serial_flow_control: None,
            serial_data_bits: None,
            serial_stop_bits: None,
            serial_parity: None,
            serial_set_dtr: None,
            serial_set_rts: None,
            serial_line_ending: None,
            tcp_ip_address: None,
            tcp_port: None,
            tcp_line_ending: None,
            simulated_line_ending: None,
            writer_polling_interval: None,
            writer_queue_timeout: None,
            max_commands_queued: None,
            confirmation_flow_control: None,
            reported_location_confirmation: None,
            interpolation_max_steps: None,
            interpolation_jerk_steps: None,
            interpolation_time_step: None,
            interpolation_min_step: None,
            junction_deviation: None,
            commands: Vec::new(),
        };
        match short.as_str() {
            "GcodeDriver" | "GcodeAsyncDriver" => {
                values.motion_control_type = Some("ToolpathFeedRate".to_owned());
                values.communications = Some("serial".to_owned());
                values.connection_keep_alive = Some(false);
                values.sync_initial_location = Some(false);
                values.allow_unhomed_motion = Some(false);
                values.units = Some(LengthUnit::Millimeters);
                values.max_feed_rate = Some(0.0);
                values.timeout_milliseconds = Some(20_000);
                values.connect_wait_time_milliseconds = Some(3_000);
                values.dollar_wait_time_milliseconds = Some(50);
                values.visual_homing_enabled = Some(true);
                values.using_letter_variables = Some(true);
                values.supporting_pre_move = Some(false);
                values.infinity_timeout_milliseconds = Some(60_000);
                values.serial_port_name = Some(String::new());
                values.serial_baud = Some(115_200);
                values.serial_flow_control = Some("Off".to_owned());
                values.serial_data_bits = Some("Eight".to_owned());
                values.serial_stop_bits = Some("One".to_owned());
                values.serial_parity = Some("None".to_owned());
                values.serial_set_dtr = Some(false);
                values.serial_set_rts = Some(false);
                values.serial_line_ending = Some("LF".to_owned());
                values.tcp_ip_address = Some("127.0.0.1".to_owned());
                values.tcp_port = Some(23);
                values.tcp_line_ending = Some("LF".to_owned());
                values.simulated_line_ending = Some("LF".to_owned());
                if short == "GcodeAsyncDriver" {
                    values.writer_polling_interval = Some(100);
                    values.writer_queue_timeout = Some(60_000);
                    values.max_commands_queued = Some(1_000);
                    values.confirmation_flow_control = Some(true);
                    values.reported_location_confirmation = Some(true);
                    values.interpolation_max_steps = Some(32);
                    values.interpolation_jerk_steps = Some(4);
                    values.interpolation_time_step = Some(0.001);
                    values.interpolation_min_step = Some(16);
                    values.junction_deviation = Some(Length::new(0.02, LengthUnit::Millimeters));
                }
            }
            "NullDriver" => values.feed_rate_mm_per_minute = Some(5000.0),
            _ => {}
        }
        values
    }

    pub fn class_short_name(&self) -> &str {
        motion_short_class(&self.class_name)
    }

    pub fn validate(&self) -> Result<()> {
        validate_identifier("driver", &self.id)?;
        if let Some(name) = &self.name {
            ensure_no_control_characters("driver name", name)?;
        }
        validate_motion_class(
            "driver",
            &self.class_name,
            &[
                "GcodeDriver",
                "GcodeAsyncDriver",
                "NullDriver",
                "NeoDen4Driver",
            ],
        )?;
        validate_choice(
            "driver motion-control-type",
            &self.motion_control_type,
            &[
                "ToolpathFeedRate",
                "EuclideanAxisLimits",
                "ConstantAcceleration",
                "ModeratedConstantAcceleration",
                "SimpleSCurve",
                "Simulated3rdOrderControl",
                "Full3rdOrderControl",
            ],
        )?;
        validate_choice(
            "driver communications",
            &self.communications,
            &["serial", "tcp"],
        )?;
        validate_choice(
            "driver serial flow-control",
            &self.serial_flow_control,
            &["Off", "RtsCts", "XonXoff"],
        )?;
        validate_choice(
            "driver serial data-bits",
            &self.serial_data_bits,
            &["Five", "Six", "Seven", "Eight"],
        )?;
        validate_choice(
            "driver serial stop-bits",
            &self.serial_stop_bits,
            &["One", "OnePointFive", "Two"],
        )?;
        validate_choice(
            "driver serial parity",
            &self.serial_parity,
            &["None", "Odd", "Even", "Mark", "Space"],
        )?;
        for (label, value) in [
            ("serial line-ending-type", &self.serial_line_ending),
            ("tcp line-ending-type", &self.tcp_line_ending),
            ("simulated line-ending-type", &self.simulated_line_ending),
        ] {
            validate_choice(&format!("driver {label}"), value, &["CR", "LF", "CRLF"])?;
        }
        if let Some(port) = &self.serial_port_name {
            ensure_no_control_characters("driver serial port-name", port)?;
        }
        if let Some(excludes) = &self.compression_excludes {
            ensure_no_control_characters("driver compression-excludes", excludes)?;
        }
        if let Some(baud) = self.serial_baud {
            ensure!(baud > 0, "driver serial baud must be positive");
        }
        if let Some(port) = self.tcp_port {
            ensure!(port > 0, "driver TCP port must be positive");
        }
        if let Some(rate) = self.max_feed_rate {
            ensure!(
                rate.is_finite() && rate >= 0.0,
                "driver max-feed-rate must be finite and non-negative"
            );
        }
        if let Some(rate) = self.feed_rate_mm_per_minute {
            ensure!(
                rate.is_finite() && rate >= 0.0,
                "driver feed-rate-mm-per-minute must be finite and non-negative"
            );
        }
        for (label, value) in [
            ("backlash-offset-x", self.backlash_offset_x),
            ("backlash-offset-y", self.backlash_offset_y),
            ("backlash-offset-z", self.backlash_offset_z),
            ("backlash-offset-r", self.backlash_offset_r),
            ("non-squareness-factor", self.non_squareness_factor),
            ("backlash-feed-rate-factor", self.backlash_feed_rate_factor),
            ("interpolation-time-step", self.interpolation_time_step),
        ] {
            if let Some(value) = value {
                ensure!(value.is_finite(), "driver {label} must be finite");
            }
        }
        if let Some(value) = self.backlash_feed_rate_factor {
            ensure!(
                value >= 0.0,
                "driver backlash-feed-rate-factor must not be negative"
            );
        }
        if let Some(value) = self.interpolation_time_step {
            ensure!(
                value > 0.0,
                "driver interpolation-time-step must be positive"
            );
        }
        for (label, value) in [
            ("timeout-milliseconds", self.timeout_milliseconds),
            (
                "infinity-timeout-milliseconds",
                self.infinity_timeout_milliseconds,
            ),
            ("max-commands-queued", self.max_commands_queued),
            ("interpolation-max-steps", self.interpolation_max_steps),
            ("interpolation-min-step", self.interpolation_min_step),
        ] {
            if let Some(value) = value {
                ensure!(value > 0, "driver {label} must be positive");
            }
        }
        for (label, value) in [
            (
                "connect-wait-time-milliseconds",
                self.connect_wait_time_milliseconds,
            ),
            (
                "dollar-wait-time-milliseconds",
                self.dollar_wait_time_milliseconds,
            ),
            ("interpolation-jerk-steps", self.interpolation_jerk_steps),
        ] {
            if let Some(value) = value {
                ensure!(value >= 0, "driver {label} must not be negative");
            }
        }
        for (label, value) in [
            ("writer-polling-interval", self.writer_polling_interval),
            ("writer-queue-timeout", self.writer_queue_timeout),
        ] {
            if let Some(value) = value {
                ensure!(value > 0, "driver {label} must be positive");
            }
        }
        ensure!(
            !(self.using_letter_variables == Some(true) && self.supporting_pre_move == Some(true)),
            "driver cannot enable both using-letter-variables and supporting-pre-move"
        );
        if let Some(location) = &self.homing_fiducial_location {
            location.validate()?;
        }
        if let Some(deviation) = self.junction_deviation {
            ensure!(
                deviation.units().is_some(),
                "driver junction-deviation requires units"
            );
            ensure!(
                deviation.value().is_finite() && deviation.value() >= 0.0,
                "driver junction-deviation must be a finite non-negative length"
            );
        }
        if let Some(text) = &self.firmware_configuration {
            let _ = escape_xml_text(text)?;
        }
        validate_driver_commands(&self.commands)
    }

    /// Read one saved driver from complete `machine.xml` content.
    pub fn from_xml(source: &str, id: &str) -> Result<Self> {
        let doc = Document::parse(source).context("parsing machine.xml")?;
        let root = doc.root_element();
        ensure!(
            root.has_tag_name("openpnp-machine"),
            "machine.xml: expected <openpnp-machine>, found <{}>",
            root.tag_name().name()
        );
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let drivers = xml::child(machine, "drivers").context("missing <drivers> element")?;
        let entry = find_single_motion_entry(drivers, "driver", id)?;
        Self::from_node(entry)
    }

    fn from_node(node: Element<'_, '_>) -> Result<Self> {
        let id = xml::required(node, "id")?.trim().to_owned();
        let class_name = node
            .attribute("class")
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        let bool_attr = |names: &[&str]| optional_alias_bool_attr(node, names);
        let f64_attr = |names: &[&str]| optional_alias_f64_attr(node, names);
        let i32_attr = |names: &[&str]| optional_alias_i32_attr(node, names);
        let i64_attr = |names: &[&str]| optional_alias_i64_attr(node, names);
        let serial = child_by_names(node, &["serial"]);
        let tcp = child_by_names(node, &["tcp"]);
        let simulated = child_by_names(node, &["simulated"]);
        let unit_attr = match present_string_attr(node, &["units"]) {
            Some(raw) => Some(
                LengthUnit::parse(&raw).with_context(|| format!("invalid driver {id} units"))?,
            ),
            None => None,
        };
        Ok(Self {
            id,
            name: optional_alias_string_attr(node, &["name"]),
            class_name,
            motion_control_type: enum_attr(node, &["motion-control-type", "motionControlType"]),
            communications: enum_attr(node, &["communications"]),
            connection_keep_alive: bool_attr(&["connection-keep-alive", "connectionKeepAlive"])?,
            sync_initial_location: bool_attr(&["sync-initial-location", "syncInitialLocation"])?,
            allow_unhomed_motion: bool_attr(&["allow-unhomed-motion", "allowUnhomedMotion"])?,
            units: unit_attr,
            max_feed_rate: f64_attr(&["max-feed-rate", "maxFeedRate"])?,
            backlash_offset_x: f64_attr(&["backlash-offset-x", "backlashOffsetX"])?,
            backlash_offset_y: f64_attr(&["backlash-offset-y", "backlashOffsetY"])?,
            backlash_offset_z: f64_attr(&["backlash-offset-z", "backlashOffsetZ"])?,
            backlash_offset_r: f64_attr(&["backlash-offset-r", "backlashOffsetR"])?,
            non_squareness_factor: f64_attr(&["non-squareness-factor", "nonSquarenessFactor"])?,
            backlash_feed_rate_factor: f64_attr(&[
                "backlash-feed-rate-factor",
                "backlashFeedRateFactor",
            ])?,
            timeout_milliseconds: i32_attr(&["timeout-milliseconds", "timeoutMilliseconds"])?,
            connect_wait_time_milliseconds: i32_attr(&[
                "connect-wait-time-milliseconds",
                "connectWaitTimeMilliseconds",
            ])?,
            dollar_wait_time_milliseconds: i32_attr(&[
                "dollar-wait-time-milliseconds",
                "dollarWaitTimeMilliseconds",
            ])?,
            visual_homing_enabled: bool_attr(&["visual-homing-enabled", "visualHomingEnabled"])?,
            backslash_escaped_characters_enabled: bool_attr(&[
                "backslash-escaped-characters-enabled",
                "backslashEscapedCharactersEnabled",
            ])?,
            remove_comments: bool_attr(&["remove-comments", "removeComments"])?,
            compress_gcode: bool_attr(&["compress-gcode", "compressGcode"])?,
            compression_excludes: present_string_attr(
                node,
                &["compression-excludes", "compressionExcludes"],
            ),
            logging_gcode: bool_attr(&["logging-gcode", "loggingGcode"])?,
            supporting_pre_move: bool_attr(&["supporting-pre-move", "supportingPreMove"])?,
            using_letter_variables: bool_attr(&["using-letter-variables", "usingLetterVariables"])?,
            infinity_timeout_milliseconds: i32_attr(&[
                "infinity-timeout-milliseconds",
                "infinityTimeoutMilliseconds",
            ])?,
            homing_fiducial_location: optional_motion_location_child(
                node,
                &["homing-fiducial-location", "homingFiducialLocation"],
            )?,
            feed_rate_mm_per_minute: f64_attr(&["feed-rate-mm-per-minute", "feedRateMmPerMinute"])?,
            send_on_change_feed_rate: optional_bool_child_attr(
                node,
                &["send-on-change-feed-rate", "sendOnChangeFeedRate"],
                &["send-on-change", "sendOnChange"],
            )?,
            send_on_change_acceleration: optional_bool_child_attr(
                node,
                &["send-on-change-acceleration", "sendOnChangeAcceleration"],
                &["send-on-change", "sendOnChange"],
            )?,
            send_on_change_jerk: optional_bool_child_attr(
                node,
                &["send-on-change-jerk", "sendOnChangeJerk"],
                &["send-on-change", "sendOnChange"],
            )?,
            firmware_configuration: driver_firmware_configuration(node),
            serial_port_name: serial
                .and_then(|n| present_string_attr(n, &["port-name", "portName"])),
            serial_baud: serial
                .map(|n| u32_attr_node(n, &["baud"]))
                .transpose()?
                .flatten(),
            serial_flow_control: serial
                .and_then(|n| enum_attr(n, &["flow-control", "flowControl"])),
            serial_data_bits: serial.and_then(|n| enum_attr(n, &["data-bits", "dataBits"])),
            serial_stop_bits: serial.and_then(|n| enum_attr(n, &["stop-bits", "stopBits"])),
            serial_parity: serial.and_then(|n| enum_attr(n, &["parity"])),
            serial_set_dtr: serial
                .map(|n| optional_alias_bool_attr(n, &["set-dtr", "setDtr"]))
                .transpose()?
                .flatten(),
            serial_set_rts: serial
                .map(|n| optional_alias_bool_attr(n, &["set-rts", "setRts"]))
                .transpose()?
                .flatten(),
            serial_line_ending: serial
                .and_then(|n| enum_attr(n, &["line-ending-type", "lineEndingType"])),
            tcp_ip_address: tcp.and_then(|n| present_string_attr(n, &["ip-address", "ipAddress"])),
            tcp_port: tcp
                .map(|n| u16_attr_node(n, &["port"]))
                .transpose()?
                .flatten(),
            tcp_line_ending: tcp
                .and_then(|n| enum_attr(n, &["line-ending-type", "lineEndingType"])),
            simulated_line_ending: simulated
                .and_then(|n| enum_attr(n, &["line-ending-type", "lineEndingType"])),
            writer_polling_interval: i64_attr(&[
                "writer-polling-interval",
                "writerPollingInterval",
            ])?,
            writer_queue_timeout: i64_attr(&["writer-queue-timeout", "writerQueueTimeout"])?,
            max_commands_queued: i32_attr(&["max-commands-queued", "maxCommandsQueued"])?,
            confirmation_flow_control: bool_attr(&[
                "confirmation-flow-control",
                "confirmationFlowControl",
            ])?,
            reported_location_confirmation: bool_attr(&[
                "reported-location-confirmation",
                "reportedLocationConfirmation",
            ])?,
            interpolation_max_steps: i32_attr(&[
                "interpolation-max-steps",
                "interpolationMaxSteps",
            ])?,
            interpolation_jerk_steps: i32_attr(&[
                "interpolation-jerk-steps",
                "interpolationJerkSteps",
            ])?,
            interpolation_time_step: f64_attr(&[
                "interpolation-time-step",
                "interpolationTimeStep",
            ])?,
            interpolation_min_step: i32_attr(&["interpolation-min-step", "interpolationMinStep"])?,
            junction_deviation: optional_length_child_alias(
                node,
                &["junction-deviation", "junctionDeviation"],
            )?,
            commands: parse_driver_commands(node)?,
        })
    }
}

fn canonical_driver_class(class_name: &str) -> String {
    if class_name.is_empty() || class_name.contains('.') {
        return class_name.to_owned();
    }
    match class_name {
        "GcodeDriver" | "GcodeAsyncDriver" | "NullDriver" => {
            format!("org.openpnp.machine.reference.driver.{class_name}")
        }
        "NeoDen4Driver" => "org.openpnp.machine.neoden4.NeoDen4Driver".to_owned(),
        other => other.to_owned(),
    }
}

fn canonical_actuator_class(class_name: &str) -> String {
    if class_name.is_empty() || class_name.contains('.') {
        return class_name.to_owned();
    }
    match class_name {
        "ReferenceActuator" | "HttpActuator" | "ScriptActuator" => {
            format!("org.openpnp.machine.reference.{class_name}")
        }
        "ThermistorToLinearSensorActuator" => {
            "org.openpnp.machine.reference.actuator.ThermistorToLinearSensorActuator".to_owned()
        }
        "NeoDen4FeederActuator" => "org.openpnp.machine.neoden4.NeoDen4FeederActuator".to_owned(),
        other => other.to_owned(),
    }
}

fn canonical_signaler_class(class_name: &str) -> String {
    if class_name.is_empty() || class_name.contains('.') {
        return class_name.to_owned();
    }
    match class_name {
        "ActuatorSignaler" | "SoundSignaler" => {
            format!("org.openpnp.machine.reference.signaler.{class_name}")
        }
        "Neoden4Signaler" => "org.openpnp.machine.neoden4.Neoden4Signaler".to_owned(),
        other => other.to_owned(),
    }
}

fn motion_short_class(class_name: &str) -> &str {
    class_name.rsplit('.').next().unwrap_or(class_name)
}

fn validate_motion_class(kind: &str, class_name: &str, known_short: &[&str]) -> Result<()> {
    ensure!(
        !class_name.trim().is_empty(),
        "{kind} class name must not be empty"
    );
    ensure!(
        class_name.trim() == class_name,
        "{kind} class name must not have leading or trailing whitespace"
    );
    ensure_no_control_characters("{kind} class name", class_name)?;
    if !class_name.contains('.') {
        ensure!(
            known_short.contains(&class_name),
            "unsupported {kind} class {class_name:?}"
        );
    } else {
        ensure!(
            !class_name.trim_matches('.').is_empty()
                && class_name.rsplit('.').next().is_some_and(|s| !s.is_empty()),
            "invalid {kind} class name {class_name:?}"
        );
    }
    Ok(())
}

fn validate_choice(label: &str, value: &Option<String>, choices: &[&str]) -> Result<()> {
    if let Some(value) = value {
        ensure!(
            choices.contains(&value.as_str()),
            "invalid {label} {value:?}"
        );
    }
    Ok(())
}

fn validate_driver_commands(commands: &[DriverCommandEdit]) -> Result<()> {
    let mut seen = HashSet::new();
    for command in commands {
        let kind = command.command_type.trim();
        ensure!(!kind.is_empty(), "driver command type must not be empty");
        ensure!(
            kind == command.command_type,
            "driver command type must not have leading or trailing whitespace"
        );
        crate::model::DriverCommandType::parse(kind)?;
        if let Some(mount) = &command.head_mountable_id {
            ensure!(
                !mount.trim().is_empty(),
                "driver command head-mountable-id must not be empty"
            );
            ensure!(
                mount.trim() == mount,
                "driver command head-mountable-id must not have leading or trailing whitespace"
            );
            ensure_no_control_characters("driver command head-mountable-id", mount)?;
        }
        ensure!(
            seen.insert((
                command.command_type.clone(),
                command.head_mountable_id.clone()
            )),
            "duplicate driver command for {} head-mountable-id {:?}",
            command.command_type,
            command.head_mountable_id
        );
        for line in &command.lines {
            let _ = escape_xml_text(line)?;
        }
    }
    Ok(())
}

fn find_single_motion_entry<'a, 'input>(
    container: Element<'a, 'input>,
    tag: &str,
    id: &str,
) -> Result<Element<'a, 'input>> {
    let matches = container
        .children()
        .filter(|node| {
            node.is_element() && node.has_tag_name(tag) && node.attribute("id") == Some(id)
        })
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [] => bail!("unknown {tag} {id:?}"),
        [entry] => Ok(*entry),
        _ => bail!("duplicate {tag} ID {id:?}"),
    }
}

fn find_attr_any<'a>(node: Element<'a, '_>, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| node.attribute(*name))
}

fn present_string_attr(node: Element<'_, '_>, names: &[&str]) -> Option<String> {
    find_attr_any(node, names).map(str::to_owned)
}

fn enum_attr(node: Element<'_, '_>, names: &[&str]) -> Option<String> {
    find_attr_any(node, names)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn child_by_names<'a, 'input>(
    parent: Element<'a, 'input>,
    names: &[&str],
) -> Option<Element<'a, 'input>> {
    parent
        .children()
        .find(|node| node.is_element() && names.iter().any(|name| node.has_tag_name(*name)))
}

fn optional_alias_i64_attr(node: Element<'_, '_>, names: &[&str]) -> Result<Option<i64>> {
    find_attr_any(node, names)
        .map(|raw| {
            raw.trim()
                .parse::<i64>()
                .with_context(|| format!("invalid {} {raw:?}", names[0]))
        })
        .transpose()
}

fn optional_alias_u32_attr(node: Element<'_, '_>, names: &[&str]) -> Result<Option<u32>> {
    find_attr_any(node, names)
        .map(|raw| {
            raw.trim()
                .parse::<u32>()
                .with_context(|| format!("invalid {} {raw:?}", names[0]))
        })
        .transpose()
}

fn optional_alias_u16_attr(node: Element<'_, '_>, names: &[&str]) -> Result<Option<u16>> {
    find_attr_any(node, names)
        .map(|raw| {
            raw.trim()
                .parse::<u16>()
                .with_context(|| format!("invalid {} {raw:?}", names[0]))
        })
        .transpose()
}

fn u32_attr_node(node: Element<'_, '_>, names: &[&str]) -> Result<Option<u32>> {
    optional_alias_u32_attr(node, names)
}

fn u16_attr_node(node: Element<'_, '_>, names: &[&str]) -> Result<Option<u16>> {
    optional_alias_u16_attr(node, names)
}

fn optional_motion_location_child(
    node: Element<'_, '_>,
    names: &[&str],
) -> Result<Option<MotionLocation>> {
    let Some(child) = child_by_names(node, names) else {
        return Ok(None);
    };
    FeederLocation::from_node(child)
        .map(Some)
        .with_context(|| format!("reading <{}> location", child.tag_name().name()))
}

fn optional_length_child_alias(node: Element<'_, '_>, names: &[&str]) -> Result<Option<Length>> {
    let Some(child) = child_by_names(node, names) else {
        return Ok(None);
    };
    let units_name = xml::required(child, "units")?;
    let units = LengthUnit::parse(units_name)
        .with_context(|| format!("invalid {} units {units_name:?}", names[0]))?;
    let raw = xml::required(child, "value")?;
    let value = raw
        .trim()
        .parse::<f64>()
        .with_context(|| format!("invalid {} value {raw:?}", names[0]))?;
    ensure!(value.is_finite(), "non-finite {}", names[0]);
    Ok(Some(Length::new(value, units)))
}

fn optional_bool_child_attr(
    parent: Element<'_, '_>,
    child_names: &[&str],
    attr_names: &[&str],
) -> Result<Option<bool>> {
    let Some(child) = child_by_names(parent, child_names) else {
        return Ok(None);
    };
    optional_alias_bool_attr(child, attr_names)
}

fn driver_firmware_configuration(node: Element<'_, '_>) -> Option<String> {
    let detected = child_by_names(node, &["detected-firmware", "detectedFirmware"]);
    let reported = child_by_names(node, &["reported-axes", "reportedAxes"]);
    let configured = child_by_names(node, &["configured-axes", "configuredAxes"]);
    if detected.is_none() && reported.is_none() && configured.is_none() {
        return None;
    }
    let text = |child: Option<Element<'_, '_>>| -> String {
        child.and_then(|node| node.text()).unwrap_or("").to_owned()
    };
    Some(format!(
        "{}\n\n{}\n\n{}",
        text(detected),
        text(reported),
        text(configured)
    ))
}

fn send_on_change_markup(element: &str, value: bool, variable: &str) -> String {
    format!(
        "<{element} send-on-change=\"{value}\" relative-deviation=\"0.001\" variable=\"{variable}\"/>"
    )
}

#[allow(clippy::too_many_arguments)]
fn apply_send_on_change_child(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    variable: &str,
    existing: &Option<bool>,
    values: &Option<bool>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let Some(node) = child_by_names(entry, names) else {
        if let Some(value) = values {
            appended.push(send_on_change_markup(canonical, *value, variable));
        }
        return Ok(());
    };
    match values {
        Some(value) => {
            let attribute = ["send-on-change", "sendOnChange"]
                .iter()
                .find(|name| node.attribute_node(**name).is_some())
                .copied()
                .unwrap_or("send-on-change");
            update_attribute(
                source,
                node,
                attribute,
                Some(if *value { "true" } else { "false" }),
                edits,
            )
        }
        None => {
            edits.push(Edit {
                range: removable_line_range(source, node),
                replacement: String::new(),
            });
            Ok(())
        }
    }
}

fn parse_driver_commands(node: Element<'_, '_>) -> Result<Vec<DriverCommandEdit>> {
    let mut commands = Vec::new();
    for command in node
        .children()
        .filter(|child| child.is_element() && child.has_tag_name("command"))
    {
        let command_type = command
            .attribute("type")
            .context("driver command requires type")?
            .trim()
            .to_owned();
        let head_mountable_id =
            present_string_attr(command, &["head-mountable-id", "headMountableId"])
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty());
        let lines = command
            .children()
            .filter(|child| child.is_element() && child.has_tag_name("text"))
            .map(|child| child.text().unwrap_or("").to_owned())
            .collect::<Vec<_>>();
        commands.push(DriverCommandEdit {
            command_type,
            head_mountable_id,
            lines,
        });
    }
    Ok(commands)
}

/// List all saved `<driver>` entries from complete `machine.xml` content.
pub fn driver_values_xml(source: &str) -> Result<Vec<DriverValues>> {
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let Some(drivers) = xml::child(machine, "drivers") else {
        return Ok(Vec::new());
    };
    let mut values = Vec::new();
    let mut ids = HashSet::new();
    for entry in drivers
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("driver"))
    {
        let id = xml::required(entry, "id")?.trim().to_owned();
        ensure!(ids.insert(id.clone()), "duplicate driver ID {id:?}");
        values.push(
            DriverValues::from_node(entry).with_context(|| format!("reading driver {id:?}"))?,
        );
    }
    Ok(values)
}

/// List all saved `<driver>` entries from a `machine.xml` file.
pub fn driver_values_file(machine_xml: impl AsRef<Path>) -> Result<Vec<DriverValues>> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    driver_values_xml(&source).with_context(|| format!("reading {}", path.display()))
}

/// Add a `<driver>` entry to `machine.xml` content without touching other markup.
pub fn add_driver_xml(source: &str, values: &DriverValues) -> Result<String> {
    values.validate()?;
    ensure!(
        values.firmware_configuration.is_none(),
        "driver firmware-configuration is read-only and cannot be set when adding a driver"
    );
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    if let Some(drivers) = xml::child(machine, "drivers") {
        for entry in drivers
            .children()
            .filter(|node| node.is_element() && node.has_tag_name("driver"))
        {
            if entry.attribute("id") == Some(values.id.as_str()) {
                bail!("duplicate driver ID {:?}", values.id);
            }
        }
    }
    let markup = driver_markup(values)?;
    let mut edits = Vec::new();
    match xml::child(machine, "drivers") {
        Some(drivers) => append_children(source, drivers, vec![markup], &mut edits)?,
        None => append_children(
            source,
            machine,
            vec![format!("<drivers>{markup}</drivers>")],
            &mut edits,
        )?,
    }
    let updated = apply_edits(source, edits)?;
    driver_values_xml(&updated)?;
    Ok(updated)
}

/// Update an existing `<driver>` entry in `machine.xml` content losslessly.
pub fn update_driver_xml(source: &str, values: &DriverValues) -> Result<String> {
    values.validate()?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let drivers = xml::child(machine, "drivers").context("missing <drivers> element")?;
    let entry = find_single_motion_entry(drivers, "driver", &values.id)?;
    let existing = DriverValues::from_node(entry)
        .with_context(|| format!("reading driver {:?}", values.id))?;
    ensure!(
        existing.firmware_configuration == values.firmware_configuration,
        "driver firmware-configuration is read-only and cannot be changed"
    );
    let mut edits = Vec::new();
    let mut appended = Vec::new();
    if existing.class_name != values.class_name {
        update_attribute(source, entry, "class", Some(&values.class_name), &mut edits)?;
    }
    apply_driver_fields(source, entry, &existing, values, &mut edits)?;
    apply_driver_children(source, entry, &existing, values, &mut edits, &mut appended)?;
    if !appended.is_empty() {
        append_children(source, entry, appended, &mut edits)?;
    }
    let updated = apply_edits(source, edits)?;
    driver_values_xml(&updated)?;
    Ok(updated)
}

/// Remove one `<driver>` entry from `machine.xml` content.
pub fn remove_driver_xml(source: &str, id: &str) -> Result<String> {
    validate_identifier("driver", id)?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let drivers = xml::child(machine, "drivers").context("missing <drivers> element")?;
    let entry = find_single_motion_entry(drivers, "driver", id)?;
    let references = collect_driver_references(machine, id, entry.range());
    ensure!(
        references.is_empty(),
        "cannot remove driver {id:?}: referenced by {}",
        references.join(", ")
    );
    let edits = vec![Edit {
        range: removable_line_range(source, entry),
        replacement: String::new(),
    }];
    let updated = apply_edits(source, edits)?;
    driver_values_xml(&updated)?;
    Ok(updated)
}

/// Add a driver to an existing `machine.xml` file and save atomically.
pub fn add_driver(machine_xml: impl AsRef<Path>, values: &DriverValues) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated =
        add_driver_xml(&source, values).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Update an existing driver in `machine.xml` and save atomically.
pub fn update_driver(machine_xml: impl AsRef<Path>, values: &DriverValues) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated = update_driver_xml(&source, values)
        .with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Remove an existing driver from `machine.xml` and save atomically.
pub fn remove_driver(machine_xml: impl AsRef<Path>, id: &str) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated =
        remove_driver_xml(&source, id).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

fn apply_optional_alias_i64_attr(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<i64>,
    values: &Option<i64>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let attribute = names
        .iter()
        .find(|name| entry.attribute_node(**name).is_some())
        .copied()
        .unwrap_or(canonical);
    let value = values.map(|value| value.to_string());
    update_attribute(source, entry, attribute, value.as_deref(), edits)
}

fn apply_optional_alias_u32_attr(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<u32>,
    values: &Option<u32>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let attribute = names
        .iter()
        .find(|name| entry.attribute_node(**name).is_some())
        .copied()
        .unwrap_or(canonical);
    let value = values.map(|value| value.to_string());
    update_attribute(source, entry, attribute, value.as_deref(), edits)
}

fn apply_optional_alias_u16_attr(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<u16>,
    values: &Option<u16>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let attribute = names
        .iter()
        .find(|name| entry.attribute_node(**name).is_some())
        .copied()
        .unwrap_or(canonical);
    let value = values.map(|value| value.to_string());
    update_attribute(source, entry, attribute, value.as_deref(), edits)
}

fn apply_driver_fields(
    source: &str,
    entry: Element<'_, '_>,
    existing: &DriverValues,
    values: &DriverValues,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing.name != values.name {
        apply_optional_alias_string_attr(
            source,
            entry,
            &["name"],
            "name",
            &existing.name,
            &values.name,
            edits,
        )?;
    }
    apply_optional_alias_string_attr(
        source,
        entry,
        &["motion-control-type", "motionControlType"],
        "motion-control-type",
        &existing.motion_control_type,
        &values.motion_control_type,
        edits,
    )?;
    apply_optional_alias_string_attr(
        source,
        entry,
        &["communications"],
        "communications",
        &existing.communications,
        &values.communications,
        edits,
    )?;
    for (names, existing_value, values_value) in [
        (
            &["connection-keep-alive", "connectionKeepAlive"][..],
            &existing.connection_keep_alive,
            &values.connection_keep_alive,
        ),
        (
            &["sync-initial-location", "syncInitialLocation"][..],
            &existing.sync_initial_location,
            &values.sync_initial_location,
        ),
        (
            &["allow-unhomed-motion", "allowUnhomedMotion"][..],
            &existing.allow_unhomed_motion,
            &values.allow_unhomed_motion,
        ),
        (
            &["visual-homing-enabled", "visualHomingEnabled"][..],
            &existing.visual_homing_enabled,
            &values.visual_homing_enabled,
        ),
        (
            &[
                "backslash-escaped-characters-enabled",
                "backslashEscapedCharactersEnabled",
            ][..],
            &existing.backslash_escaped_characters_enabled,
            &values.backslash_escaped_characters_enabled,
        ),
        (
            &["remove-comments", "removeComments"][..],
            &existing.remove_comments,
            &values.remove_comments,
        ),
        (
            &["compress-gcode", "compressGcode"][..],
            &existing.compress_gcode,
            &values.compress_gcode,
        ),
        (
            &["logging-gcode", "loggingGcode"][..],
            &existing.logging_gcode,
            &values.logging_gcode,
        ),
        (
            &["supporting-pre-move", "supportingPreMove"][..],
            &existing.supporting_pre_move,
            &values.supporting_pre_move,
        ),
        (
            &["using-letter-variables", "usingLetterVariables"][..],
            &existing.using_letter_variables,
            &values.using_letter_variables,
        ),
        (
            &["confirmation-flow-control", "confirmationFlowControl"][..],
            &existing.confirmation_flow_control,
            &values.confirmation_flow_control,
        ),
        (
            &[
                "reported-location-confirmation",
                "reportedLocationConfirmation",
            ][..],
            &existing.reported_location_confirmation,
            &values.reported_location_confirmation,
        ),
    ] {
        apply_optional_alias_bool_attr(
            source,
            entry,
            names,
            names[0],
            existing_value,
            values_value,
            edits,
        )?;
    }
    if existing.units != values.units {
        let value = values.units.map(units_name);
        update_attribute(source, entry, "units", value, edits)?;
    }
    for (names, existing_value, values_value) in [
        (
            &["max-feed-rate", "maxFeedRate"][..],
            &existing.max_feed_rate,
            &values.max_feed_rate,
        ),
        (
            &["backlash-offset-x", "backlashOffsetX"][..],
            &existing.backlash_offset_x,
            &values.backlash_offset_x,
        ),
        (
            &["backlash-offset-y", "backlashOffsetY"][..],
            &existing.backlash_offset_y,
            &values.backlash_offset_y,
        ),
        (
            &["backlash-offset-z", "backlashOffsetZ"][..],
            &existing.backlash_offset_z,
            &values.backlash_offset_z,
        ),
        (
            &["backlash-offset-r", "backlashOffsetR"][..],
            &existing.backlash_offset_r,
            &values.backlash_offset_r,
        ),
        (
            &["non-squareness-factor", "nonSquarenessFactor"][..],
            &existing.non_squareness_factor,
            &values.non_squareness_factor,
        ),
        (
            &["backlash-feed-rate-factor", "backlashFeedRateFactor"][..],
            &existing.backlash_feed_rate_factor,
            &values.backlash_feed_rate_factor,
        ),
        (
            &["interpolation-time-step", "interpolationTimeStep"][..],
            &existing.interpolation_time_step,
            &values.interpolation_time_step,
        ),
        (
            &["feed-rate-mm-per-minute", "feedRateMmPerMinute"][..],
            &existing.feed_rate_mm_per_minute,
            &values.feed_rate_mm_per_minute,
        ),
    ] {
        apply_optional_alias_f64_attr(
            source,
            entry,
            names,
            names[0],
            existing_value,
            values_value,
            edits,
        )?;
    }
    for (names, existing_value, values_value) in [
        (
            &["timeout-milliseconds", "timeoutMilliseconds"][..],
            &existing.timeout_milliseconds,
            &values.timeout_milliseconds,
        ),
        (
            &[
                "connect-wait-time-milliseconds",
                "connectWaitTimeMilliseconds",
            ][..],
            &existing.connect_wait_time_milliseconds,
            &values.connect_wait_time_milliseconds,
        ),
        (
            &[
                "dollar-wait-time-milliseconds",
                "dollarWaitTimeMilliseconds",
            ][..],
            &existing.dollar_wait_time_milliseconds,
            &values.dollar_wait_time_milliseconds,
        ),
        (
            &[
                "infinity-timeout-milliseconds",
                "infinityTimeoutMilliseconds",
            ][..],
            &existing.infinity_timeout_milliseconds,
            &values.infinity_timeout_milliseconds,
        ),
        (
            &["max-commands-queued", "maxCommandsQueued"][..],
            &existing.max_commands_queued,
            &values.max_commands_queued,
        ),
        (
            &["interpolation-max-steps", "interpolationMaxSteps"][..],
            &existing.interpolation_max_steps,
            &values.interpolation_max_steps,
        ),
        (
            &["interpolation-jerk-steps", "interpolationJerkSteps"][..],
            &existing.interpolation_jerk_steps,
            &values.interpolation_jerk_steps,
        ),
        (
            &["interpolation-min-step", "interpolationMinStep"][..],
            &existing.interpolation_min_step,
            &values.interpolation_min_step,
        ),
    ] {
        apply_optional_alias_i32_attr(
            source,
            entry,
            names,
            names[0],
            existing_value,
            values_value,
            edits,
        )?;
    }
    apply_optional_alias_i64_attr(
        source,
        entry,
        &["writer-polling-interval", "writerPollingInterval"],
        "writer-polling-interval",
        &existing.writer_polling_interval,
        &values.writer_polling_interval,
        edits,
    )?;
    apply_optional_alias_i64_attr(
        source,
        entry,
        &["writer-queue-timeout", "writerQueueTimeout"],
        "writer-queue-timeout",
        &existing.writer_queue_timeout,
        &values.writer_queue_timeout,
        edits,
    )?;
    apply_optional_alias_string_attr(
        source,
        entry,
        &["compression-excludes", "compressionExcludes"],
        "compression-excludes",
        &existing.compression_excludes,
        &values.compression_excludes,
        edits,
    )?;
    Ok(())
}

fn apply_driver_children(
    source: &str,
    entry: Element<'_, '_>,
    existing: &DriverValues,
    values: &DriverValues,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    apply_motion_location_child(
        source,
        entry,
        &["homing-fiducial-location", "homingFiducialLocation"],
        "homing-fiducial-location",
        &existing.homing_fiducial_location,
        values.homing_fiducial_location.as_ref(),
        edits,
        appended,
    )?;
    apply_optional_length_child_alias(
        source,
        entry,
        &["junction-deviation", "junctionDeviation"],
        "junction-deviation",
        &existing.junction_deviation,
        &values.junction_deviation,
        edits,
        appended,
    )?;
    apply_driver_serial(source, entry, existing, values, edits, appended)?;
    apply_driver_tcp(source, entry, existing, values, edits, appended)?;
    apply_driver_simulated(source, entry, existing, values, edits, appended)?;
    apply_send_on_change_child(
        source,
        entry,
        &["send-on-change-feed-rate", "sendOnChangeFeedRate"],
        "send-on-change-feed-rate",
        "FeedRate",
        &existing.send_on_change_feed_rate,
        &values.send_on_change_feed_rate,
        edits,
        appended,
    )?;
    apply_send_on_change_child(
        source,
        entry,
        &["send-on-change-acceleration", "sendOnChangeAcceleration"],
        "send-on-change-acceleration",
        "Acceleration",
        &existing.send_on_change_acceleration,
        &values.send_on_change_acceleration,
        edits,
        appended,
    )?;
    apply_send_on_change_child(
        source,
        entry,
        &["send-on-change-jerk", "sendOnChangeJerk"],
        "send-on-change-jerk",
        "Jerk",
        &existing.send_on_change_jerk,
        &values.send_on_change_jerk,
        edits,
        appended,
    )?;
    apply_driver_commands(
        source,
        entry,
        &existing.commands,
        &values.commands,
        edits,
        appended,
    )?;
    Ok(())
}

fn apply_driver_serial(
    source: &str,
    entry: Element<'_, '_>,
    existing: &DriverValues,
    values: &DriverValues,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    let changed = existing.serial_port_name != values.serial_port_name
        || existing.serial_baud != values.serial_baud
        || existing.serial_flow_control != values.serial_flow_control
        || existing.serial_data_bits != values.serial_data_bits
        || existing.serial_stop_bits != values.serial_stop_bits
        || existing.serial_parity != values.serial_parity
        || existing.serial_set_dtr != values.serial_set_dtr
        || existing.serial_set_rts != values.serial_set_rts
        || existing.serial_line_ending != values.serial_line_ending;
    if !changed {
        return Ok(());
    }
    let any_new = values.serial_port_name.is_some()
        || values.serial_baud.is_some()
        || values.serial_flow_control.is_some()
        || values.serial_data_bits.is_some()
        || values.serial_stop_bits.is_some()
        || values.serial_parity.is_some()
        || values.serial_set_dtr.is_some()
        || values.serial_set_rts.is_some()
        || values.serial_line_ending.is_some();
    let node = child_by_names(entry, &["serial"]);
    if !any_new {
        if let Some(node) = node {
            edits.push(Edit {
                range: removable_line_range(source, node),
                replacement: String::new(),
            });
        }
        return Ok(());
    }
    match node {
        Some(node) => {
            apply_optional_alias_string_attr(
                source,
                node,
                &["line-ending-type", "lineEndingType"],
                "line-ending-type",
                &existing.serial_line_ending,
                &values.serial_line_ending,
                edits,
            )?;
            apply_optional_alias_string_attr(
                source,
                node,
                &["port-name", "portName"],
                "port-name",
                &existing.serial_port_name,
                &values.serial_port_name,
                edits,
            )?;
            apply_optional_alias_u32_attr(
                source,
                node,
                &["baud"],
                "baud",
                &existing.serial_baud,
                &values.serial_baud,
                edits,
            )?;
            apply_optional_alias_string_attr(
                source,
                node,
                &["flow-control", "flowControl"],
                "flow-control",
                &existing.serial_flow_control,
                &values.serial_flow_control,
                edits,
            )?;
            apply_optional_alias_string_attr(
                source,
                node,
                &["data-bits", "dataBits"],
                "data-bits",
                &existing.serial_data_bits,
                &values.serial_data_bits,
                edits,
            )?;
            apply_optional_alias_string_attr(
                source,
                node,
                &["stop-bits", "stopBits"],
                "stop-bits",
                &existing.serial_stop_bits,
                &values.serial_stop_bits,
                edits,
            )?;
            apply_optional_alias_string_attr(
                source,
                node,
                &["parity"],
                "parity",
                &existing.serial_parity,
                &values.serial_parity,
                edits,
            )?;
            apply_optional_alias_bool_attr(
                source,
                node,
                &["set-dtr", "setDtr"],
                "set-dtr",
                &existing.serial_set_dtr,
                &values.serial_set_dtr,
                edits,
            )?;
            apply_optional_alias_bool_attr(
                source,
                node,
                &["set-rts", "setRts"],
                "set-rts",
                &existing.serial_set_rts,
                &values.serial_set_rts,
                edits,
            )?;
        }
        None => {
            let mut markup = String::from("<serial");
            push_string_attr(
                &mut markup,
                "line-ending-type",
                values.serial_line_ending.as_deref(),
            )?;
            push_string_attr(&mut markup, "port-name", values.serial_port_name.as_deref())?;
            push_num_attr(&mut markup, "baud", values.serial_baud);
            push_string_attr(
                &mut markup,
                "flow-control",
                values.serial_flow_control.as_deref(),
            )?;
            push_string_attr(&mut markup, "data-bits", values.serial_data_bits.as_deref())?;
            push_string_attr(&mut markup, "stop-bits", values.serial_stop_bits.as_deref())?;
            push_string_attr(&mut markup, "parity", values.serial_parity.as_deref())?;
            push_bool_attr(&mut markup, "set-dtr", values.serial_set_dtr);
            push_bool_attr(&mut markup, "set-rts", values.serial_set_rts);
            markup.push_str("/>");
            appended.push(markup);
        }
    }
    Ok(())
}

fn apply_driver_tcp(
    source: &str,
    entry: Element<'_, '_>,
    existing: &DriverValues,
    values: &DriverValues,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    let changed = existing.tcp_ip_address != values.tcp_ip_address
        || existing.tcp_port != values.tcp_port
        || existing.tcp_line_ending != values.tcp_line_ending;
    if !changed {
        return Ok(());
    }
    let any_new = values.tcp_ip_address.is_some()
        || values.tcp_port.is_some()
        || values.tcp_line_ending.is_some();
    let node = child_by_names(entry, &["tcp"]);
    if !any_new {
        if let Some(node) = node {
            edits.push(Edit {
                range: removable_line_range(source, node),
                replacement: String::new(),
            });
        }
        return Ok(());
    }
    match node {
        Some(node) => {
            apply_optional_alias_string_attr(
                source,
                node,
                &["line-ending-type", "lineEndingType"],
                "line-ending-type",
                &existing.tcp_line_ending,
                &values.tcp_line_ending,
                edits,
            )?;
            apply_optional_alias_string_attr(
                source,
                node,
                &["ip-address", "ipAddress"],
                "ip-address",
                &existing.tcp_ip_address,
                &values.tcp_ip_address,
                edits,
            )?;
            apply_optional_alias_u16_attr(
                source,
                node,
                &["port"],
                "port",
                &existing.tcp_port,
                &values.tcp_port,
                edits,
            )?;
        }
        None => {
            let mut markup = String::from("<tcp");
            push_string_attr(
                &mut markup,
                "line-ending-type",
                values.tcp_line_ending.as_deref(),
            )?;
            push_string_attr(&mut markup, "ip-address", values.tcp_ip_address.as_deref())?;
            push_num_attr(&mut markup, "port", values.tcp_port);
            markup.push_str("/>");
            appended.push(markup);
        }
    }
    Ok(())
}

fn apply_driver_simulated(
    source: &str,
    entry: Element<'_, '_>,
    existing: &DriverValues,
    values: &DriverValues,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    if existing.simulated_line_ending == values.simulated_line_ending {
        return Ok(());
    }
    let node = child_by_names(entry, &["simulated"]);
    match (node, &values.simulated_line_ending) {
        (Some(node), Some(value)) => {
            apply_optional_alias_string_attr(
                source,
                node,
                &["line-ending-type", "lineEndingType"],
                "line-ending-type",
                &existing.simulated_line_ending,
                &Some(value.clone()),
                edits,
            )?;
        }
        (Some(node), None) => edits.push(Edit {
            range: removable_line_range(source, node),
            replacement: String::new(),
        }),
        (None, Some(value)) => {
            let mut markup = String::from("<simulated");
            push_string_attr(&mut markup, "line-ending-type", Some(value.as_str()))?;
            markup.push_str("/>");
            appended.push(markup);
        }
        (None, None) => {}
    }
    Ok(())
}

fn apply_driver_commands(
    source: &str,
    entry: Element<'_, '_>,
    existing: &[DriverCommandEdit],
    values: &[DriverCommandEdit],
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let nodes = entry
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("command"))
        .collect::<Vec<_>>();
    for node in nodes {
        edits.push(Edit {
            range: removable_line_range(source, node),
            replacement: String::new(),
        });
    }
    for command in values {
        appended.push(driver_command_markup(command)?);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_motion_location_child(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<MotionLocation>,
    values: Option<&MotionLocation>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    if existing == &values.copied() {
        return Ok(());
    }
    if let Some(location) = values {
        location.validate()?;
    }
    let node = child_by_names(entry, names);
    match (node, existing, values) {
        (Some(node), Some(old), Some(new)) => {
            if old.units != new.units {
                update_attribute(source, node, "units", Some(units_name(new.units)), edits)?;
            }
            for (attribute, old_value, new_value) in [
                ("x", old.x, new.x),
                ("y", old.y, new.y),
                ("z", old.z, new.z),
                ("rotation", old.rotation, new.rotation),
            ] {
                if old_value != new_value {
                    update_attribute(
                        source,
                        node,
                        attribute,
                        Some(&format_number(new_value)),
                        edits,
                    )?;
                }
            }
        }
        (Some(node), _, Some(new)) => replace_range(
            node.range(),
            feeder_location_markup(node.tag_name().name(), new)?,
            edits,
        ),
        (Some(node), _, None) => edits.push(Edit {
            range: removable_line_range(source, node),
            replacement: String::new(),
        }),
        (None, _, Some(new)) => appended.push(feeder_location_markup(canonical, new)?),
        (None, _, None) => {}
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_optional_length_child_alias(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<Length>,
    values: &Option<Length>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    if let Some(length) = values {
        ensure!(length.units().is_some(), "{canonical} requires units");
        ensure!(
            length.value().is_finite() && length.value() >= 0.0,
            "{canonical} must be a finite non-negative length"
        );
    }
    let node = child_by_names(entry, names);
    match (node, values) {
        (Some(node), None) => edits.push(Edit {
            range: removable_line_range(source, node),
            replacement: String::new(),
        }),
        (Some(node), Some(length)) => {
            replace_range(
                node.range(),
                length_markup(node.tag_name().name(), *length)?,
                edits,
            );
        }
        (None, Some(length)) => appended.push(length_markup(canonical, *length)?),
        (None, None) => {}
    }
    Ok(())
}

fn push_string_attr(markup: &mut String, name: &str, value: Option<&str>) -> Result<()> {
    if let Some(value) = value {
        markup.push_str(&format!(" {name}=\"{}\"", escape_xml_attribute(value)?));
    }
    Ok(())
}

fn push_bool_attr(markup: &mut String, name: &str, value: Option<bool>) {
    if let Some(value) = value {
        markup.push_str(&format!(" {name}=\"{value}\""));
    }
}

fn push_num_attr<T: ToString>(markup: &mut String, name: &str, value: Option<T>) {
    if let Some(value) = value {
        markup.push_str(&format!(" {name}=\"{}\"", value.to_string()));
    }
}

fn push_f64_attr(markup: &mut String, name: &str, value: Option<f64>) {
    if let Some(value) = value {
        markup.push_str(&format!(" {name}=\"{}\"", format_number(value)));
    }
}

fn driver_command_markup(command: &DriverCommandEdit) -> Result<String> {
    let mut markup = format!(
        "<command type=\"{}\"",
        escape_xml_attribute(&command.command_type)?
    );
    if let Some(mount) = &command.head_mountable_id {
        push_string_attr(&mut markup, "head-mountable-id", Some(mount))?;
    }
    if command.lines.is_empty() {
        markup.push_str("/>");
    } else {
        markup.push('>');
        for line in &command.lines {
            if line.is_empty() {
                markup.push_str("<text/>");
            } else {
                markup.push_str(&format!("<text>{}</text>", escape_xml_text(line)?));
            }
        }
        markup.push_str("</command>");
    }
    Ok(markup)
}

fn driver_markup(values: &DriverValues) -> Result<String> {
    let mut markup = format!(
        "<driver class=\"{}\" id=\"{}\"",
        escape_xml_attribute(&values.class_name)?,
        escape_xml_attribute(&values.id)?
    );
    push_string_attr(&mut markup, "name", values.name.as_deref())?;
    push_string_attr(
        &mut markup,
        "motion-control-type",
        values.motion_control_type.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "communications",
        values.communications.as_deref(),
    )?;
    push_bool_attr(
        &mut markup,
        "connection-keep-alive",
        values.connection_keep_alive,
    );
    push_bool_attr(
        &mut markup,
        "sync-initial-location",
        values.sync_initial_location,
    );
    push_bool_attr(
        &mut markup,
        "allow-unhomed-motion",
        values.allow_unhomed_motion,
    );
    if let Some(units) = values.units {
        push_string_attr(&mut markup, "units", Some(units_name(units)))?;
    }
    push_f64_attr(&mut markup, "max-feed-rate", values.max_feed_rate);
    push_f64_attr(&mut markup, "backlash-offset-x", values.backlash_offset_x);
    push_f64_attr(&mut markup, "backlash-offset-y", values.backlash_offset_y);
    push_f64_attr(&mut markup, "backlash-offset-z", values.backlash_offset_z);
    push_f64_attr(&mut markup, "backlash-offset-r", values.backlash_offset_r);
    push_f64_attr(
        &mut markup,
        "non-squareness-factor",
        values.non_squareness_factor,
    );
    push_f64_attr(
        &mut markup,
        "backlash-feed-rate-factor",
        values.backlash_feed_rate_factor,
    );
    push_num_attr(
        &mut markup,
        "timeout-milliseconds",
        values.timeout_milliseconds,
    );
    push_num_attr(
        &mut markup,
        "connect-wait-time-milliseconds",
        values.connect_wait_time_milliseconds,
    );
    push_num_attr(
        &mut markup,
        "dollar-wait-time-milliseconds",
        values.dollar_wait_time_milliseconds,
    );
    push_bool_attr(
        &mut markup,
        "visual-homing-enabled",
        values.visual_homing_enabled,
    );
    push_bool_attr(
        &mut markup,
        "backslash-escaped-characters-enabled",
        values.backslash_escaped_characters_enabled,
    );
    push_bool_attr(&mut markup, "remove-comments", values.remove_comments);
    push_bool_attr(&mut markup, "compress-gcode", values.compress_gcode);
    push_string_attr(
        &mut markup,
        "compression-excludes",
        values.compression_excludes.as_deref(),
    )?;
    push_bool_attr(&mut markup, "logging-gcode", values.logging_gcode);
    push_bool_attr(
        &mut markup,
        "supporting-pre-move",
        values.supporting_pre_move,
    );
    push_bool_attr(
        &mut markup,
        "using-letter-variables",
        values.using_letter_variables,
    );
    push_num_attr(
        &mut markup,
        "infinity-timeout-milliseconds",
        values.infinity_timeout_milliseconds,
    );
    push_f64_attr(
        &mut markup,
        "feed-rate-mm-per-minute",
        values.feed_rate_mm_per_minute,
    );
    push_num_attr(
        &mut markup,
        "writer-polling-interval",
        values.writer_polling_interval,
    );
    push_num_attr(
        &mut markup,
        "writer-queue-timeout",
        values.writer_queue_timeout,
    );
    push_num_attr(
        &mut markup,
        "max-commands-queued",
        values.max_commands_queued,
    );
    push_bool_attr(
        &mut markup,
        "confirmation-flow-control",
        values.confirmation_flow_control,
    );
    push_bool_attr(
        &mut markup,
        "reported-location-confirmation",
        values.reported_location_confirmation,
    );
    push_num_attr(
        &mut markup,
        "interpolation-max-steps",
        values.interpolation_max_steps,
    );
    push_num_attr(
        &mut markup,
        "interpolation-jerk-steps",
        values.interpolation_jerk_steps,
    );
    push_f64_attr(
        &mut markup,
        "interpolation-time-step",
        values.interpolation_time_step,
    );
    push_num_attr(
        &mut markup,
        "interpolation-min-step",
        values.interpolation_min_step,
    );
    let mut children = Vec::new();
    let has_serial = values.serial_port_name.is_some()
        || values.serial_baud.is_some()
        || values.serial_flow_control.is_some()
        || values.serial_data_bits.is_some()
        || values.serial_stop_bits.is_some()
        || values.serial_parity.is_some()
        || values.serial_set_dtr.is_some()
        || values.serial_set_rts.is_some()
        || values.serial_line_ending.is_some();
    if has_serial {
        let mut serial = String::from("<serial");
        push_string_attr(
            &mut serial,
            "line-ending-type",
            values.serial_line_ending.as_deref(),
        )?;
        push_string_attr(&mut serial, "port-name", values.serial_port_name.as_deref())?;
        push_num_attr(&mut serial, "baud", values.serial_baud);
        push_string_attr(
            &mut serial,
            "flow-control",
            values.serial_flow_control.as_deref(),
        )?;
        push_string_attr(&mut serial, "data-bits", values.serial_data_bits.as_deref())?;
        push_string_attr(&mut serial, "stop-bits", values.serial_stop_bits.as_deref())?;
        push_string_attr(&mut serial, "parity", values.serial_parity.as_deref())?;
        push_bool_attr(&mut serial, "set-dtr", values.serial_set_dtr);
        push_bool_attr(&mut serial, "set-rts", values.serial_set_rts);
        serial.push_str("/>");
        children.push(serial);
    }
    if values.tcp_ip_address.is_some()
        || values.tcp_port.is_some()
        || values.tcp_line_ending.is_some()
    {
        let mut tcp = String::from("<tcp");
        push_string_attr(
            &mut tcp,
            "line-ending-type",
            values.tcp_line_ending.as_deref(),
        )?;
        push_string_attr(&mut tcp, "ip-address", values.tcp_ip_address.as_deref())?;
        push_num_attr(&mut tcp, "port", values.tcp_port);
        tcp.push_str("/>");
        children.push(tcp);
    }
    if let Some(ending) = &values.simulated_line_ending {
        children.push(format!(
            "<simulated line-ending-type=\"{}\"/>",
            escape_xml_attribute(ending)?
        ));
    }
    if let Some(location) = &values.homing_fiducial_location {
        children.push(feeder_location_markup(
            "homing-fiducial-location",
            location,
        )?);
    }
    if let Some(deviation) = values.junction_deviation {
        children.push(length_markup("junction-deviation", deviation)?);
    }
    for (value, element, variable) in [
        (
            values.send_on_change_feed_rate,
            "send-on-change-feed-rate",
            "FeedRate",
        ),
        (
            values.send_on_change_acceleration,
            "send-on-change-acceleration",
            "Acceleration",
        ),
        (values.send_on_change_jerk, "send-on-change-jerk", "Jerk"),
    ] {
        if let Some(value) = value {
            children.push(send_on_change_markup(element, value, variable));
        }
    }
    for command in &values.commands {
        children.push(driver_command_markup(command)?);
    }
    if children.is_empty() {
        markup.push_str("/>");
    } else {
        markup.push('>');
        markup.push_str(&children.concat());
        markup.push_str("</driver>");
    }
    Ok(markup)
}

fn collect_driver_references(
    machine: Element<'_, '_>,
    driver_id: &str,
    skip: Range<usize>,
) -> Vec<String> {
    let mut refs = Vec::new();
    let mut stack = vec![machine];
    while let Some(node) = stack.pop() {
        let range = node.range();
        if range.start >= skip.start && range.end <= skip.end {
            continue;
        }
        let tag = node.tag_name().name();
        let normalized_tag: String = tag
            .chars()
            .filter(|c| *c != '-' && *c != '_')
            .flat_map(char::to_lowercase)
            .collect();
        if normalized_tag == "driverid" && node.text().map(str::trim) == Some(driver_id) {
            refs.push(format!("<{tag}>"));
        }
        for attr in node.attributes() {
            let normalized: String = attr
                .name()
                .chars()
                .filter(|c| *c != '-' && *c != '_')
                .flat_map(char::to_lowercase)
                .collect();
            if normalized == "driverid" && attr.value().trim() == driver_id {
                refs.push(format!("<{tag} {}> ", attr.name()));
            }
        }
        for child in node.children().filter(|child| child.is_element()) {
            stack.push(child);
        }
    }
    refs
}

/// One value cell of an actuator profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActuatorProfileValueEdit {
    pub class_name: Option<String>,
    pub value: String,
}

/// One named profile of a `Profile` actuator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActuatorProfileEdit {
    pub name: String,
    pub default_on: bool,
    pub default_off: bool,
    pub value1: Option<ActuatorProfileValueEdit>,
    pub value2: Option<ActuatorProfileValueEdit>,
    pub value3: Option<ActuatorProfileValueEdit>,
    pub value4: Option<ActuatorProfileValueEdit>,
    pub value5: Option<ActuatorProfileValueEdit>,
    pub value6: Option<ActuatorProfileValueEdit>,
}

impl ActuatorProfileEdit {
    pub fn value(&self, actuator_number: usize) -> Option<&ActuatorProfileValueEdit> {
        match actuator_number {
            1 => self.value1.as_ref(),
            2 => self.value2.as_ref(),
            3 => self.value3.as_ref(),
            4 => self.value4.as_ref(),
            5 => self.value5.as_ref(),
            6 => self.value6.as_ref(),
            _ => None,
        }
    }

    pub fn set_value(&mut self, actuator_number: usize, value: Option<ActuatorProfileValueEdit>) {
        match actuator_number {
            1 => self.value1 = value,
            2 => self.value2 = value,
            3 => self.value3 = value,
            4 => self.value4 = value,
            5 => self.value5 = value,
            6 => self.value6 = value,
            _ => {}
        }
    }
}

/// Saved `ReferenceActuatorProfiles` with up to six linked actuators.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActuatorProfilesEdit {
    pub actuator_ids: [Option<String>; 6],
    pub profiles: Vec<ActuatorProfileEdit>,
}

/// Saved `ActuatorInterlockMonitor` settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InterlockMonitorValues {
    pub interlock_type: Option<String>,
    pub interlock_axis1_id: Option<String>,
    pub interlock_axis2_id: Option<String>,
    pub interlock_axis3_id: Option<String>,
    pub interlock_axis4_id: Option<String>,
    pub confirmation_good_min: Option<f64>,
    pub confirmation_good_max: Option<f64>,
    pub confirmation_pattern: Option<String>,
    pub confirmation_by_regex: Option<bool>,
    pub conditional_actuator_id: Option<String>,
    pub conditional_actuator_state: Option<String>,
    pub conditional_speed_min: Option<f64>,
    pub conditional_speed_max: Option<f64>,
}

/// Class-specific actuator settings edited without touching other XML.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActuatorSettings {
    pub http_on_url: Option<String>,
    pub http_off_url: Option<String>,
    pub http_param_url: Option<String>,
    pub http_read_url: Option<String>,
    pub http_regex: Option<String>,
    pub script_name: Option<String>,
    pub thermistor_a: Option<f64>,
    pub thermistor_b: Option<f64>,
    pub thermistor_c: Option<f64>,
    pub thermistor_adc_max: Option<f64>,
    pub thermistor_v_ref: Option<f64>,
    pub thermistor_r1: Option<f64>,
    pub thermistor_r2: Option<f64>,
    pub thermistor_scale: Option<f64>,
    pub thermistor_offset: Option<f64>,
    pub interlock_monitor: Option<InterlockMonitorValues>,
    pub actuator_profiles: Option<ActuatorProfilesEdit>,
}

/// User-editable fields of one `<actuator>` entry in `machine.xml` or a head.
#[derive(Clone, Debug, PartialEq)]
pub struct ActuatorValues {
    pub id: String,
    pub name: Option<String>,
    pub class_name: String,
    /// `None` for a machine-level actuator, otherwise the owning head ID.
    pub head_id: Option<String>,
    pub value_type: Option<String>,
    pub value_type_confirmed: Option<bool>,
    pub default_on_double: Option<f64>,
    pub default_on_string: Option<String>,
    pub default_off_double: Option<f64>,
    pub default_off_string: Option<String>,
    pub interlock_actuator: Option<bool>,
    pub driver_id: Option<String>,
    pub index: Option<i32>,
    pub coordinated_before_actuate: Option<bool>,
    pub coordinated_after_actuate: Option<bool>,
    pub coordinated_before_read: Option<bool>,
    pub coordinated_before_actuate_enum: Option<String>,
    pub coordinated_after_actuate_enum: Option<String>,
    pub coordinated_before_read_enum: Option<String>,
    pub axis_x_id: Option<String>,
    pub axis_y_id: Option<String>,
    pub axis_z_id: Option<String>,
    pub axis_rotation_id: Option<String>,
    pub head_offsets: Option<MotionLocation>,
    pub safe_z: Option<Length>,
    pub enabled_actuation: Option<String>,
    pub homed_actuation: Option<String>,
    pub disabled_actuation: Option<String>,
    pub settings: ActuatorSettings,
}

impl ActuatorValues {
    /// Build a new actuator with sensible defaults for the selected class.
    pub fn default_for_class(id: impl Into<String>, class_name: &str) -> Self {
        let class_name = canonical_actuator_class(class_name.trim());
        let short = motion_short_class(&class_name);
        let mut settings = ActuatorSettings::default();
        let value_type = match short {
            "ThermistorToLinearSensorActuator" => {
                settings.thermistor_a = Some(0.000722378300319346);
                settings.thermistor_b = Some(0.000216301852054578);
                settings.thermistor_c = Some(9.2641025635702e-08);
                settings.thermistor_adc_max = Some(4095.0);
                settings.thermistor_v_ref = Some(3.3);
                settings.thermistor_r1 = Some(0.0);
                settings.thermistor_r2 = Some(4700.0);
                settings.thermistor_scale = Some(1.0);
                settings.thermistor_offset = Some(0.0);
                Some("Double".to_owned())
            }
            _ => Some("Boolean".to_owned()),
        };
        Self {
            id: id.into(),
            name: None,
            class_name,
            head_id: None,
            value_type,
            value_type_confirmed: None,
            default_on_double: None,
            default_on_string: None,
            default_off_double: None,
            default_off_string: None,
            interlock_actuator: None,
            driver_id: None,
            index: Some(0),
            coordinated_before_actuate: None,
            coordinated_after_actuate: None,
            coordinated_before_read: None,
            coordinated_before_actuate_enum: None,
            coordinated_after_actuate_enum: None,
            coordinated_before_read_enum: None,
            axis_x_id: None,
            axis_y_id: None,
            axis_z_id: None,
            axis_rotation_id: None,
            head_offsets: Some(FeederLocation {
                units: LengthUnit::Millimeters,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                rotation: 0.0,
            }),
            safe_z: None,
            enabled_actuation: None,
            homed_actuation: None,
            disabled_actuation: None,
            settings,
        }
    }

    pub fn class_short_name(&self) -> &str {
        motion_short_class(&self.class_name)
    }

    pub fn validate(&self) -> Result<()> {
        validate_identifier("actuator", &self.id)?;
        if let Some(head_id) = &self.head_id {
            validate_identifier("head", head_id)?;
        }
        if let Some(name) = &self.name {
            ensure_no_control_characters("actuator name", name)?;
        }
        validate_motion_class(
            "actuator",
            &self.class_name,
            &[
                "ReferenceActuator",
                "HttpActuator",
                "ScriptActuator",
                "ThermistorToLinearSensorActuator",
                "NeoDen4FeederActuator",
            ],
        )?;
        validate_choice(
            "actuator value-type",
            &self.value_type,
            &["Double", "Boolean", "String", "Profile"],
        )?;
        validate_choice(
            "actuator coordinated-before-actuate-enum",
            &self.coordinated_before_actuate_enum,
            &[
                "None",
                "CommandStillstand",
                "WaitForStillstand",
                "WaitForUnconditionalCoordination",
            ],
        )?;
        validate_choice(
            "actuator coordinated-after-actuate-enum",
            &self.coordinated_after_actuate_enum,
            &[
                "None",
                "CommandStillstand",
                "WaitForStillstand",
                "WaitForUnconditionalCoordination",
            ],
        )?;
        validate_choice(
            "actuator coordinated-before-read-enum",
            &self.coordinated_before_read_enum,
            &[
                "None",
                "CommandStillstand",
                "WaitForStillstand",
                "WaitForUnconditionalCoordination",
            ],
        )?;
        for (label, value) in [
            ("enabled-actuation", &self.enabled_actuation),
            ("homed-actuation", &self.homed_actuation),
            ("disabled-actuation", &self.disabled_actuation),
        ] {
            validate_choice(
                &format!("actuator {label}"),
                value,
                &[
                    "LeaveAsIs",
                    "AssumeUnknown",
                    "AssumeActuatedOff",
                    "AssumeActuatedOn",
                    "ActuateOff",
                    "ActuateOn",
                ],
            )?;
        }
        for (label, value) in [
            ("driver ID", &self.driver_id),
            ("axis X ID", &self.axis_x_id),
            ("axis Y ID", &self.axis_y_id),
            ("axis Z ID", &self.axis_z_id),
            ("axis rotation ID", &self.axis_rotation_id),
        ] {
            if let Some(value) = value {
                ensure!(
                    !value.trim().is_empty() && value.trim() == value,
                    "actuator {label} must be non-empty without surrounding whitespace"
                );
                ensure_no_control_characters(&format!("actuator {label}"), value)?;
            }
        }
        for (label, value) in [
            ("default-on-double", self.default_on_double),
            ("default-off-double", self.default_off_double),
        ] {
            if let Some(value) = value {
                ensure!(value.is_finite(), "actuator {label} must be finite");
            }
        }
        for (label, value) in [
            ("default-on-string", &self.default_on_string),
            ("default-off-string", &self.default_off_string),
        ] {
            if let Some(value) = value {
                let _ = escape_xml_attribute(value)?;
                ensure_no_control_characters(&format!("actuator {label}"), value)?;
            }
        }
        if let Some(location) = &self.head_offsets {
            location.validate()?;
        }
        if let Some(safe_z) = self.safe_z {
            ensure!(safe_z.units().is_some(), "actuator safe-z requires units");
            ensure!(safe_z.value().is_finite(), "actuator safe-z must be finite");
        }
        let settings = &self.settings;
        for (label, value) in [
            ("HTTP on URL", &settings.http_on_url),
            ("HTTP off URL", &settings.http_off_url),
            ("HTTP parameter URL", &settings.http_param_url),
            ("HTTP read URL", &settings.http_read_url),
            ("HTTP regex", &settings.http_regex),
            ("script name", &settings.script_name),
        ] {
            if let Some(value) = value {
                let _ = escape_xml_text(value)?;
                ensure_no_control_characters(&format!("actuator {label}"), value)?;
            }
        }
        for (label, value) in [
            ("thermistor a", settings.thermistor_a),
            ("thermistor b", settings.thermistor_b),
            ("thermistor c", settings.thermistor_c),
            ("thermistor adc-max", settings.thermistor_adc_max),
            ("thermistor v-ref", settings.thermistor_v_ref),
            ("thermistor r1", settings.thermistor_r1),
            ("thermistor r2", settings.thermistor_r2),
            ("thermistor scale", settings.thermistor_scale),
            ("thermistor offset", settings.thermistor_offset),
        ] {
            if let Some(value) = value {
                ensure!(value.is_finite(), "actuator {label} must be finite");
            }
        }
        if let Some(adc_max) = settings.thermistor_adc_max {
            ensure!(
                adc_max > 0.0,
                "actuator thermistor adc-max must be positive"
            );
        }
        if let Some(interlock) = &settings.interlock_monitor {
            interlock.validate()?;
        }
        if let Some(profiles) = &settings.actuator_profiles {
            profiles.validate()?;
        }
        Ok(())
    }

    /// Read one saved actuator from complete `machine.xml` content.
    pub fn from_xml(source: &str, id: &str) -> Result<Self> {
        let doc = Document::parse(source).context("parsing machine.xml")?;
        let root = doc.root_element();
        ensure!(
            root.has_tag_name("openpnp-machine"),
            "machine.xml: expected <openpnp-machine>, found <{}>",
            root.tag_name().name()
        );
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let entries = collect_actuator_entries(machine);
        let matches = entries
            .into_iter()
            .filter(|(entry, _)| entry.attribute("id") == Some(id))
            .collect::<Vec<_>>();
        match matches.as_slice() {
            [] => bail!("unknown actuator {id:?}"),
            [(entry, head_id)] => Self::from_node(*entry, head_id.clone()),
            _ => bail!("duplicate actuator ID {id:?}"),
        }
    }

    fn from_node(node: Element<'_, '_>, head_id: Option<String>) -> Result<Self> {
        let id = xml::required(node, "id")?.trim().to_owned();
        let class_name = node
            .attribute("class")
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        let bool_attr = |names: &[&str]| optional_alias_bool_attr(node, names);
        let f64_attr = |names: &[&str]| optional_alias_f64_attr(node, names);
        let i32_attr = |names: &[&str]| optional_alias_i32_attr(node, names);
        let interlock_monitor = child_by_names(node, &["interlock-monitor", "interlockMonitor"])
            .map(parse_interlock_values)
            .transpose()
            .with_context(|| format!("reading actuator {id} interlock-monitor"))?;
        let actuator_profiles = child_by_names(node, &["actuator-profiles", "actuatorProfiles"])
            .map(parse_actuator_profiles_values)
            .transpose()
            .with_context(|| format!("reading actuator {id} actuator-profiles"))?;
        let settings = ActuatorSettings {
            http_on_url: child_text_value(node, &["on-url", "onUrl"]),
            http_off_url: child_text_value(node, &["off-url", "offUrl"]),
            http_param_url: child_text_value(node, &["param-url", "paramUrl"]),
            http_read_url: child_text_value(node, &["read-url", "readUrl"]),
            http_regex: child_text_value(node, &["regex"]),
            script_name: child_text_value(node, &["script-name", "scriptName"]),
            thermistor_a: f64_attr(&["a"])?,
            thermistor_b: f64_attr(&["b"])?,
            thermistor_c: f64_attr(&["c"])?,
            thermistor_adc_max: f64_attr(&["adc-max", "adcMax"])?,
            thermistor_v_ref: f64_attr(&["v-ref", "vRef"])?,
            thermistor_r1: f64_attr(&["r1"])?,
            thermistor_r2: f64_attr(&["r2"])?,
            thermistor_scale: f64_attr(&["scale"])?,
            thermistor_offset: f64_attr(&["offset"])?,
            interlock_monitor,
            actuator_profiles,
        };
        Ok(Self {
            id,
            name: optional_alias_string_attr(node, &["name"]),
            class_name,
            head_id,
            value_type: enum_attr(node, &["value-type", "valueType"]),
            value_type_confirmed: bool_attr(&["value-type-confirmed", "valueTypeConfirmed"])?,
            default_on_double: f64_attr(&["default-on-double", "defaultOnDouble"])?,
            default_on_string: present_string_attr(node, &["default-on-string", "defaultOnString"]),
            default_off_double: f64_attr(&["default-off-double", "defaultOffDouble"])?,
            default_off_string: present_string_attr(
                node,
                &["default-off-string", "defaultOffString"],
            ),
            interlock_actuator: bool_attr(&["interlock-actuator", "interlockActuator"])?,
            driver_id: optional_alias_string_attr(node, &["driver-id", "driverId"]),
            index: i32_attr(&["index"])?,
            coordinated_before_actuate: bool_attr(&[
                "coordinated-before-actuate",
                "coordinatedBeforeActuate",
            ])?,
            coordinated_after_actuate: bool_attr(&[
                "coordinated-after-actuate",
                "coordinatedAfterActuate",
            ])?,
            coordinated_before_read: bool_attr(&[
                "coordinated-before-read",
                "coordinatedBeforeRead",
            ])?,
            coordinated_before_actuate_enum: enum_attr(
                node,
                &[
                    "coordinated-before-actuate-enum",
                    "coordinatedBeforeActuateEnum",
                ],
            ),
            coordinated_after_actuate_enum: enum_attr(
                node,
                &[
                    "coordinated-after-actuate-enum",
                    "coordinatedAfterActuateEnum",
                ],
            ),
            coordinated_before_read_enum: enum_attr(
                node,
                &["coordinated-before-read-enum", "coordinatedBeforeReadEnum"],
            ),
            axis_x_id: optional_alias_string_attr(node, &["axis-X-id", "axis-x-id", "axisXId"]),
            axis_y_id: optional_alias_string_attr(node, &["axis-Y-id", "axis-y-id", "axisYId"]),
            axis_z_id: optional_alias_string_attr(node, &["axis-Z-id", "axis-z-id", "axisZId"]),
            axis_rotation_id: optional_alias_string_attr(
                node,
                &["axis-rotation-id", "axis-Rotation-id", "axisRotationId"],
            ),
            head_offsets: optional_motion_location_child(node, &["head-offsets", "headOffsets"])?,
            safe_z: optional_length_child_alias(node, &["safe-z", "safeZ"])?,
            enabled_actuation: enum_attr(node, &["enabled-actuation", "enabledActuation"]),
            homed_actuation: enum_attr(node, &["homed-actuation", "homedActuation"]),
            disabled_actuation: enum_attr(node, &["disabled-actuation", "disabledActuation"]),
            settings,
        })
    }
}

impl InterlockMonitorValues {
    fn validate(&self) -> Result<()> {
        validate_choice(
            "interlock-monitor interlock-type",
            &self.interlock_type,
            &[
                "None",
                "SignalAxesMoving",
                "SignalAxesStandingStill",
                "SignalAxesInsideSafeZone",
                "SignalAxesOutsideSafeZone",
                "SignalAxesParked",
                "SignalAxesUnparked",
                "ConfirmInRangeBeforeAxesMove",
                "ConfirmInRangeAfterAxesMove",
                "ConfirmMatchBeforeAxesMove",
                "ConfirmMatchAfterAxesMove",
            ],
        )?;
        validate_choice(
            "interlock-monitor conditional-actuator-state",
            &self.conditional_actuator_state,
            &[
                "SwitchedOff",
                "SwitchedJustOff",
                "SwitchedOn",
                "SwitchedJustOn",
                "SwitchedOffOrUnknown",
                "SwitchedJustOffOrUnknown",
                "SwitchedOnOrUnknown",
                "SwitchedJustOnOrUnknown",
            ],
        )?;
        for (label, value) in [
            ("interlock axis 1 ID", &self.interlock_axis1_id),
            ("interlock axis 2 ID", &self.interlock_axis2_id),
            ("interlock axis 3 ID", &self.interlock_axis3_id),
            ("interlock axis 4 ID", &self.interlock_axis4_id),
            ("conditional actuator ID", &self.conditional_actuator_id),
        ] {
            if let Some(value) = value {
                ensure!(
                    !value.trim().is_empty(),
                    "interlock-monitor {label} must not be empty"
                );
                ensure_no_control_characters(&format!("interlock-monitor {label}"), value)?;
            }
        }
        for (label, value) in [
            ("confirmation-good-min", self.confirmation_good_min),
            ("confirmation-good-max", self.confirmation_good_max),
            ("conditional-speed-min", self.conditional_speed_min),
            ("conditional-speed-max", self.conditional_speed_max),
        ] {
            if let Some(value) = value {
                ensure!(
                    value.is_finite(),
                    "interlock-monitor {label} must be finite"
                );
            }
        }
        if let Some(pattern) = &self.confirmation_pattern {
            let _ = escape_xml_text(pattern)?;
        }
        Ok(())
    }
}

impl ActuatorProfilesEdit {
    fn validate(&self) -> Result<()> {
        for id in self.actuator_ids.iter().flatten() {
            ensure!(
                !id.trim().is_empty(),
                "actuator-profiles linked actuator ID must not be empty"
            );
            ensure!(
                id.trim() == id,
                "actuator-profiles linked actuator ID must not have leading or trailing whitespace"
            );
            ensure_no_control_characters("actuator-profiles linked actuator ID", id)?;
        }
        let mut names = HashSet::new();
        for profile in &self.profiles {
            ensure!(
                !profile.name.trim().is_empty(),
                "actuator profile name must not be empty"
            );
            ensure!(
                profile.name.trim() == profile.name,
                "actuator profile name must not have leading or trailing whitespace"
            );
            ensure_no_control_characters("actuator profile name", &profile.name)?;
            ensure!(
                names.insert(profile.name.clone()),
                "duplicate actuator profile name {:?}",
                profile.name
            );
            ensure!(
                !(profile.default_on && profile.default_off),
                "actuator profile {:?} cannot be default-on and default-off",
                profile.name
            );
            for number in 1..=6 {
                if let Some(value) = profile.value(number) {
                    if let Some(class_name) = &value.class_name {
                        validate_motion_class_fragment("actuator profile value class", class_name)?;
                    }
                    let _ = escape_xml_text(&value.value)?;
                }
            }
        }
        Ok(())
    }
}

fn validate_motion_class_fragment(label: &str, class_name: &str) -> Result<()> {
    ensure!(!class_name.trim().is_empty(), "{label} must not be empty");
    ensure!(
        class_name.trim() == class_name,
        "{label} must not have leading or trailing whitespace"
    );
    ensure_no_control_characters(label, class_name)
}

fn head_id_of(head: Element<'_, '_>) -> String {
    head.attribute("id")
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or("head-0")
        .to_owned()
}

fn collect_actuator_entries<'a, 'input>(
    machine: Element<'a, 'input>,
) -> Vec<(Element<'a, 'input>, Option<String>)> {
    let mut entries = Vec::new();
    for child in machine.children().filter(|node| node.is_element()) {
        if child.has_tag_name("actuators") {
            for entry in child
                .children()
                .filter(|node| node.is_element() && node.has_tag_name("actuator"))
            {
                entries.push((entry, None));
            }
        } else if child.has_tag_name("heads") {
            for head in child
                .children()
                .filter(|node| node.is_element() && node.has_tag_name("head"))
            {
                let head_id = head_id_of(head);
                for container in head
                    .children()
                    .filter(|node| node.is_element() && node.has_tag_name("actuators"))
                {
                    for entry in container
                        .children()
                        .filter(|node| node.is_element() && node.has_tag_name("actuator"))
                    {
                        entries.push((entry, Some(head_id.clone())));
                    }
                }
            }
        }
    }
    entries
}

fn child_text_value(parent: Element<'_, '_>, names: &[&str]) -> Option<String> {
    child_by_names(parent, names).map(|node| node.text().unwrap_or("").trim().to_owned())
}

fn parse_interlock_values(node: Element<'_, '_>) -> Result<InterlockMonitorValues> {
    Ok(InterlockMonitorValues {
        interlock_type: enum_attr(node, &["interlock-type", "interlockType"]),
        interlock_axis1_id: optional_alias_string_attr(
            node,
            &[
                "interlock-axis1-id",
                "interlock-axis-1-id",
                "interlockAxis1Id",
            ],
        ),
        interlock_axis2_id: optional_alias_string_attr(
            node,
            &[
                "interlock-axis2-id",
                "interlock-axis-2-id",
                "interlockAxis2Id",
            ],
        ),
        interlock_axis3_id: optional_alias_string_attr(
            node,
            &[
                "interlock-axis3-id",
                "interlock-axis-3-id",
                "interlockAxis3Id",
            ],
        ),
        interlock_axis4_id: optional_alias_string_attr(
            node,
            &[
                "interlock-axis4-id",
                "interlock-axis-4-id",
                "interlockAxis4Id",
            ],
        ),
        confirmation_good_min: optional_alias_f64_attr(
            node,
            &["confirmation-good-min", "confirmationGoodMin"],
        )?,
        confirmation_good_max: optional_alias_f64_attr(
            node,
            &["confirmation-good-max", "confirmationGoodMax"],
        )?,
        confirmation_pattern: child_text_value(
            node,
            &["confirmation-pattern", "confirmationPattern"],
        )
        .or_else(|| enum_attr(node, &["confirmation-pattern", "confirmationPattern"])),
        confirmation_by_regex: optional_alias_bool_attr(
            node,
            &["confirmation-by-regex", "confirmationByRegex"],
        )?,
        conditional_actuator_id: optional_alias_string_attr(
            node,
            &["conditional-actuator-id", "conditionalActuatorId"],
        ),
        conditional_actuator_state: enum_attr(
            node,
            &["conditional-actuator-state", "conditionalActuatorState"],
        ),
        conditional_speed_min: optional_alias_f64_attr(
            node,
            &["conditional-speed-min", "conditionalSpeedMin"],
        )?,
        conditional_speed_max: optional_alias_f64_attr(
            node,
            &["conditional-speed-max", "conditionalSpeedMax"],
        )?,
    })
}

fn parse_actuator_profile_values(node: Element<'_, '_>) -> Result<ActuatorProfileEdit> {
    let value = |names: &[&str]| -> Result<Option<ActuatorProfileValueEdit>> {
        let Some(child) = child_by_names(node, names) else {
            return Ok(None);
        };
        Ok(Some(ActuatorProfileValueEdit {
            class_name: present_string_attr(child, &["class", "class-name"])
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty()),
            value: child.text().unwrap_or("").to_owned(),
        }))
    };
    Ok(ActuatorProfileEdit {
        name: node
            .attribute("name")
            .map(str::trim)
            .unwrap_or("")
            .to_owned(),
        default_on: optional_alias_bool_attr(node, &["default-on", "defaultOn"])?.unwrap_or(false),
        default_off: optional_alias_bool_attr(node, &["default-off", "defaultOff"])?
            .unwrap_or(false),
        value1: value(&["value1", "value-1"])?,
        value2: value(&["value2", "value-2"])?,
        value3: value(&["value3", "value-3"])?,
        value4: value(&["value4", "value-4"])?,
        value5: value(&["value5", "value-5"])?,
        value6: value(&["value6", "value-6"])?,
    })
}

fn parse_actuator_profiles_values(node: Element<'_, '_>) -> Result<ActuatorProfilesEdit> {
    let aliases: [[&str; 3]; 6] = [
        ["actuator1-id", "actuator-1-id", "actuator1Id"],
        ["actuator2-id", "actuator-2-id", "actuator2Id"],
        ["actuator3-id", "actuator-3-id", "actuator3Id"],
        ["actuator4-id", "actuator-4-id", "actuator4Id"],
        ["actuator5-id", "actuator-5-id", "actuator5Id"],
        ["actuator6-id", "actuator-6-id", "actuator6Id"],
    ];
    let mut actuator_ids: [Option<String>; 6] = Default::default();
    for (index, names) in aliases.iter().enumerate() {
        actuator_ids[index] = optional_alias_string_attr(node, names);
    }
    let mut profiles = Vec::new();
    for child in node.children().filter(|child| child.is_element()) {
        if child.has_tag_name("profiles") {
            for profile in child
                .children()
                .filter(|node| node.is_element() && node.has_tag_name("profile"))
            {
                profiles.push(parse_actuator_profile_values(profile)?);
            }
        } else if child.has_tag_name("profile") {
            profiles.push(parse_actuator_profile_values(child)?);
        }
    }
    Ok(ActuatorProfilesEdit {
        actuator_ids,
        profiles,
    })
}

/// List all saved `<actuator>` entries from complete `machine.xml` content.
pub fn actuator_values_xml(source: &str) -> Result<Vec<ActuatorValues>> {
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let mut values = Vec::new();
    let mut ids = HashSet::new();
    for (entry, head_id) in collect_actuator_entries(machine) {
        let id = xml::required(entry, "id")?.trim().to_owned();
        ensure!(ids.insert(id.clone()), "duplicate actuator ID {id:?}");
        values.push(
            ActuatorValues::from_node(entry, head_id)
                .with_context(|| format!("reading actuator {id:?}"))?,
        );
    }
    Ok(values)
}

/// List all saved `<actuator>` entries from a `machine.xml` file.
pub fn actuator_values_file(machine_xml: impl AsRef<Path>) -> Result<Vec<ActuatorValues>> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    actuator_values_xml(&source).with_context(|| format!("reading {}", path.display()))
}

/// Add an `<actuator>` entry to `machine.xml` content without touching other markup.
pub fn add_actuator_xml(source: &str, values: &ActuatorValues) -> Result<String> {
    values.validate()?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    if collect_actuator_entries(machine)
        .iter()
        .any(|(entry, _)| entry.attribute("id") == Some(values.id.as_str()))
    {
        bail!("duplicate actuator ID {:?}", values.id);
    }
    let markup = actuator_markup(values)?;
    let mut edits = Vec::new();
    if let Some(head_id) = &values.head_id {
        let heads = xml::child(machine, "heads").context("missing <heads> element")?;
        let matching = heads
            .children()
            .filter(|node| node.is_element() && node.has_tag_name("head"))
            .filter(|head| head_id_of(*head) == *head_id)
            .collect::<Vec<_>>();
        let head = match matching.as_slice() {
            [head] => *head,
            [] => bail!("unknown head {head_id:?}"),
            _ => bail!("duplicate head ID {head_id:?}"),
        };
        match head
            .children()
            .find(|node| node.is_element() && node.has_tag_name("actuators"))
        {
            Some(actuators) => append_children(source, actuators, vec![markup], &mut edits)?,
            None => append_children(
                source,
                head,
                vec![format!("<actuators>{markup}</actuators>")],
                &mut edits,
            )?,
        }
    } else {
        match machine
            .children()
            .find(|node| node.is_element() && node.has_tag_name("actuators"))
        {
            Some(actuators) => append_children(source, actuators, vec![markup], &mut edits)?,
            None => append_children(
                source,
                machine,
                vec![format!("<actuators>{markup}</actuators>")],
                &mut edits,
            )?,
        }
    }
    let updated = apply_edits(source, edits)?;
    actuator_values_xml(&updated)?;
    Ok(updated)
}

/// Update an existing `<actuator>` entry in `machine.xml` content losslessly.
pub fn update_actuator_xml(source: &str, values: &ActuatorValues) -> Result<String> {
    values.validate()?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let matches = collect_actuator_entries(machine)
        .into_iter()
        .filter(|(entry, _)| entry.attribute("id") == Some(values.id.as_str()))
        .collect::<Vec<_>>();
    let (entry, head_id) = match matches.as_slice() {
        [] => bail!("unknown actuator {:?}", values.id),
        [entry] => entry.clone(),
        _ => bail!("duplicate actuator ID {:?}", values.id),
    };
    let existing = ActuatorValues::from_node(entry, head_id)
        .with_context(|| format!("reading actuator {:?}", values.id))?;
    ensure!(
        existing.head_id == values.head_id,
        "cannot move actuator {:?} between machine and head; remove and add it instead",
        values.id
    );
    let mut edits = Vec::new();
    let mut appended = Vec::new();
    if existing.class_name != values.class_name {
        update_attribute(source, entry, "class", Some(&values.class_name), &mut edits)?;
    }
    apply_actuator_fields(source, entry, &existing, values, &mut edits)?;
    apply_actuator_children(source, entry, &existing, values, &mut edits, &mut appended)?;
    if !appended.is_empty() {
        append_children(source, entry, appended, &mut edits)?;
    }
    let updated = apply_edits(source, edits)?;
    actuator_values_xml(&updated)?;
    Ok(updated)
}

/// Remove one `<actuator>` entry from `machine.xml` content.
pub fn remove_actuator_xml(source: &str, id: &str) -> Result<String> {
    validate_identifier("actuator", id)?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let matches = collect_actuator_entries(machine)
        .into_iter()
        .filter(|(entry, _)| entry.attribute("id") == Some(id))
        .collect::<Vec<_>>();
    let (entry, head_id) = match matches.as_slice() {
        [] => bail!("unknown actuator {id:?}"),
        [entry] => entry.clone(),
        _ => bail!("duplicate actuator ID {id:?}"),
    };
    let existing = ActuatorValues::from_node(entry, head_id)
        .with_context(|| format!("reading actuator {id:?}"))?;
    let references =
        collect_actuator_references(machine, id, existing.name.as_deref(), entry.range());
    ensure!(
        references.is_empty(),
        "cannot remove actuator {id:?}: referenced by {}",
        references.join(", ")
    );
    let edits = vec![Edit {
        range: removable_line_range(source, entry),
        replacement: String::new(),
    }];
    let updated = apply_edits(source, edits)?;
    actuator_values_xml(&updated)?;
    Ok(updated)
}

/// Add an actuator to an existing `machine.xml` file and save atomically.
pub fn add_actuator(machine_xml: impl AsRef<Path>, values: &ActuatorValues) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated =
        add_actuator_xml(&source, values).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Update an existing actuator in `machine.xml` and save atomically.
pub fn update_actuator(machine_xml: impl AsRef<Path>, values: &ActuatorValues) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated = update_actuator_xml(&source, values)
        .with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Remove an existing actuator from `machine.xml` and save atomically.
pub fn remove_actuator(machine_xml: impl AsRef<Path>, id: &str) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated =
        remove_actuator_xml(&source, id).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

fn apply_optional_alias_f64_attr_existing(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<f64>,
    values: &Option<f64>,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let attribute = names
        .iter()
        .find(|name| entry.attribute_node(**name).is_some())
        .copied()
        .unwrap_or(canonical);
    let value = values.map(format_number);
    update_attribute(source, entry, attribute, value.as_deref(), edits)
}

fn apply_actuator_fields(
    source: &str,
    entry: Element<'_, '_>,
    existing: &ActuatorValues,
    values: &ActuatorValues,
    edits: &mut Vec<Edit>,
) -> Result<()> {
    apply_optional_alias_string_attr(
        source,
        entry,
        &["name"],
        "name",
        &existing.name,
        &values.name,
        edits,
    )?;
    apply_optional_alias_string_attr(
        source,
        entry,
        &["value-type", "valueType"],
        "value-type",
        &existing.value_type,
        &values.value_type,
        edits,
    )?;
    for (names, existing_value, values_value) in [
        (
            &["value-type-confirmed", "valueTypeConfirmed"][..],
            &existing.value_type_confirmed,
            &values.value_type_confirmed,
        ),
        (
            &["interlock-actuator", "interlockActuator"][..],
            &existing.interlock_actuator,
            &values.interlock_actuator,
        ),
        (
            &["coordinated-before-actuate", "coordinatedBeforeActuate"][..],
            &existing.coordinated_before_actuate,
            &values.coordinated_before_actuate,
        ),
        (
            &["coordinated-after-actuate", "coordinatedAfterActuate"][..],
            &existing.coordinated_after_actuate,
            &values.coordinated_after_actuate,
        ),
        (
            &["coordinated-before-read", "coordinatedBeforeRead"][..],
            &existing.coordinated_before_read,
            &values.coordinated_before_read,
        ),
    ] {
        apply_optional_alias_bool_attr(
            source,
            entry,
            names,
            names[0],
            existing_value,
            values_value,
            edits,
        )?;
    }
    apply_optional_alias_string_attr(
        source,
        entry,
        &["driver-id", "driverId"],
        "driver-id",
        &existing.driver_id,
        &values.driver_id,
        edits,
    )?;
    apply_optional_alias_i32_attr(
        source,
        entry,
        &["index"],
        "index",
        &existing.index,
        &values.index,
        edits,
    )?;
    apply_optional_alias_f64_attr_existing(
        source,
        entry,
        &["default-on-double", "defaultOnDouble"],
        "default-on-double",
        &existing.default_on_double,
        &values.default_on_double,
        edits,
    )?;
    apply_optional_alias_string_attr(
        source,
        entry,
        &["default-on-string", "defaultOnString"],
        "default-on-string",
        &existing.default_on_string,
        &values.default_on_string,
        edits,
    )?;
    apply_optional_alias_f64_attr_existing(
        source,
        entry,
        &["default-off-double", "defaultOffDouble"],
        "default-off-double",
        &existing.default_off_double,
        &values.default_off_double,
        edits,
    )?;
    apply_optional_alias_string_attr(
        source,
        entry,
        &["default-off-string", "defaultOffString"],
        "default-off-string",
        &existing.default_off_string,
        &values.default_off_string,
        edits,
    )?;
    for (names, canonical, existing_value, values_value) in [
        (
            &[
                "coordinated-before-actuate-enum",
                "coordinatedBeforeActuateEnum",
            ][..],
            "coordinated-before-actuate-enum",
            &existing.coordinated_before_actuate_enum,
            &values.coordinated_before_actuate_enum,
        ),
        (
            &[
                "coordinated-after-actuate-enum",
                "coordinatedAfterActuateEnum",
            ][..],
            "coordinated-after-actuate-enum",
            &existing.coordinated_after_actuate_enum,
            &values.coordinated_after_actuate_enum,
        ),
        (
            &["coordinated-before-read-enum", "coordinatedBeforeReadEnum"][..],
            "coordinated-before-read-enum",
            &existing.coordinated_before_read_enum,
            &values.coordinated_before_read_enum,
        ),
        (
            &["axis-X-id", "axis-x-id", "axisXId"][..],
            "axis-X-id",
            &existing.axis_x_id,
            &values.axis_x_id,
        ),
        (
            &["axis-Y-id", "axis-y-id", "axisYId"][..],
            "axis-Y-id",
            &existing.axis_y_id,
            &values.axis_y_id,
        ),
        (
            &["axis-Z-id", "axis-z-id", "axisZId"][..],
            "axis-Z-id",
            &existing.axis_z_id,
            &values.axis_z_id,
        ),
        (
            &["axis-rotation-id", "axis-Rotation-id", "axisRotationId"][..],
            "axis-rotation-id",
            &existing.axis_rotation_id,
            &values.axis_rotation_id,
        ),
        (
            &["enabled-actuation", "enabledActuation"][..],
            "enabled-actuation",
            &existing.enabled_actuation,
            &values.enabled_actuation,
        ),
        (
            &["homed-actuation", "homedActuation"][..],
            "homed-actuation",
            &existing.homed_actuation,
            &values.homed_actuation,
        ),
        (
            &["disabled-actuation", "disabledActuation"][..],
            "disabled-actuation",
            &existing.disabled_actuation,
            &values.disabled_actuation,
        ),
    ] {
        apply_optional_alias_string_attr(
            source,
            entry,
            names,
            canonical,
            existing_value,
            values_value,
            edits,
        )?;
    }
    let settings = &values.settings;
    for (names, canonical, existing_value, values_value) in [
        (
            &["a"][..],
            "a",
            &existing.settings.thermistor_a,
            &settings.thermistor_a,
        ),
        (
            &["b"][..],
            "b",
            &existing.settings.thermistor_b,
            &settings.thermistor_b,
        ),
        (
            &["c"][..],
            "c",
            &existing.settings.thermistor_c,
            &settings.thermistor_c,
        ),
        (
            &["adc-max", "adcMax"][..],
            "adc-max",
            &existing.settings.thermistor_adc_max,
            &settings.thermistor_adc_max,
        ),
        (
            &["v-ref", "vRef"][..],
            "v-ref",
            &existing.settings.thermistor_v_ref,
            &settings.thermistor_v_ref,
        ),
        (
            &["r1"][..],
            "r1",
            &existing.settings.thermistor_r1,
            &settings.thermistor_r1,
        ),
        (
            &["r2"][..],
            "r2",
            &existing.settings.thermistor_r2,
            &settings.thermistor_r2,
        ),
        (
            &["scale"][..],
            "scale",
            &existing.settings.thermistor_scale,
            &settings.thermistor_scale,
        ),
        (
            &["offset"][..],
            "offset",
            &existing.settings.thermistor_offset,
            &settings.thermistor_offset,
        ),
    ] {
        apply_optional_alias_f64_attr_existing(
            source,
            entry,
            names,
            canonical,
            existing_value,
            values_value,
            edits,
        )?;
    }
    Ok(())
}

fn apply_actuator_children(
    source: &str,
    entry: Element<'_, '_>,
    existing: &ActuatorValues,
    values: &ActuatorValues,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    apply_motion_location_child(
        source,
        entry,
        &["head-offsets", "headOffsets"],
        "head-offsets",
        &existing.head_offsets,
        values.head_offsets.as_ref(),
        edits,
        appended,
    )?;
    apply_optional_length_child_alias(
        source,
        entry,
        &["safe-z", "safeZ"],
        "safe-z",
        &existing.safe_z,
        &values.safe_z,
        edits,
        appended,
    )?;
    for (names, canonical, existing_value, values_value) in [
        (
            &["on-url", "onUrl"][..],
            "on-url",
            &existing.settings.http_on_url,
            &values.settings.http_on_url,
        ),
        (
            &["off-url", "offUrl"][..],
            "off-url",
            &existing.settings.http_off_url,
            &values.settings.http_off_url,
        ),
        (
            &["param-url", "paramUrl"][..],
            "param-url",
            &existing.settings.http_param_url,
            &values.settings.http_param_url,
        ),
        (
            &["read-url", "readUrl"][..],
            "read-url",
            &existing.settings.http_read_url,
            &values.settings.http_read_url,
        ),
        (
            &["regex"][..],
            "regex",
            &existing.settings.http_regex,
            &values.settings.http_regex,
        ),
        (
            &["script-name", "scriptName"][..],
            "script-name",
            &existing.settings.script_name,
            &values.settings.script_name,
        ),
    ] {
        apply_text_child(
            source,
            entry,
            names,
            canonical,
            existing_value,
            values_value,
            edits,
            appended,
        )?;
    }
    if existing.settings.interlock_monitor != values.settings.interlock_monitor {
        let markup = values
            .settings
            .interlock_monitor
            .as_ref()
            .map(interlock_monitor_markup)
            .transpose()?;
        apply_child_markup(
            source,
            entry,
            &["interlock-monitor", "interlockMonitor"],
            "interlock-monitor",
            markup,
            edits,
            appended,
        );
    }
    if existing.settings.actuator_profiles != values.settings.actuator_profiles {
        let markup = values
            .settings
            .actuator_profiles
            .as_ref()
            .map(actuator_profiles_markup)
            .transpose()?;
        apply_child_markup(
            source,
            entry,
            &["actuator-profiles", "actuatorProfiles"],
            "actuator-profiles",
            markup,
            edits,
            appended,
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_text_child(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    canonical: &str,
    existing: &Option<String>,
    values: &Option<String>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) -> Result<()> {
    if existing == values {
        return Ok(());
    }
    let node = child_by_names(entry, names);
    if let Some(node) = node {
        match values {
            Some(value) => {
                let tag = node.tag_name().name();
                let markup = if value.is_empty() {
                    format!("<{tag}/>")
                } else {
                    format!("<{tag}>{}</{tag}>", escape_xml_text(value)?)
                };
                replace_range(node.range(), markup, edits);
            }
            None => edits.push(Edit {
                range: removable_line_range(source, node),
                replacement: String::new(),
            }),
        }
    } else if let Some(value) = values {
        if value.is_empty() {
            appended.push(format!("<{canonical}/>"));
        } else {
            appended.push(format!(
                "<{canonical}>{}</{canonical}>",
                escape_xml_text(value)?
            ));
        }
    }
    Ok(())
}

fn apply_child_markup(
    source: &str,
    entry: Element<'_, '_>,
    names: &[&str],
    _canonical: &str,
    markup: Option<String>,
    edits: &mut Vec<Edit>,
    appended: &mut Vec<String>,
) {
    match (child_by_names(entry, names), markup) {
        (Some(node), Some(markup)) => replace_range(node.range(), markup, edits),
        (Some(node), None) => edits.push(Edit {
            range: removable_line_range(source, node),
            replacement: String::new(),
        }),
        (None, Some(markup)) => appended.push(markup),
        (None, None) => {}
    }
}

fn normalize_xml_name(name: &str) -> String {
    name.chars()
        .filter(|c| *c != '-' && *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

fn collect_actuator_references(
    machine: Element<'_, '_>,
    id: &str,
    name: Option<&str>,
    skip: Range<usize>,
) -> Vec<String> {
    let matches = |value: &str, wants_id: bool| -> bool {
        let value = value.trim();
        if wants_id {
            value == id
        } else {
            value == id || name == Some(value)
        }
    };
    let mut refs = Vec::new();
    let mut stack = vec![machine];
    while let Some(node) = stack.pop() {
        let range = node.range();
        if range.start >= skip.start && range.end <= skip.end {
            continue;
        }
        let tag = node.tag_name().name();
        let normalized_tag = normalize_xml_name(tag);
        let id_match = normalized_tag.contains("actuator")
            && normalized_tag.ends_with("id")
            && node.text().is_some_and(|value| matches(value, true));
        let name_match = normalized_tag.contains("actuator")
            && normalized_tag.ends_with("name")
            && node.text().is_some_and(|value| matches(value, false));
        if id_match || name_match {
            refs.push(format!("<{tag}>"));
        }
        for attr in node.attributes() {
            let normalized = normalize_xml_name(attr.name());
            if !normalized.contains("actuator") {
                continue;
            }
            let id_match = normalized.ends_with("id") && matches(attr.value(), true);
            let name_match = normalized.ends_with("name") && matches(attr.value(), false);
            if id_match || name_match {
                refs.push(format!("<{tag} {}={:?}>", attr.name(), attr.value()));
            }
        }
        for child in node.children().filter(|child| child.is_element()) {
            stack.push(child);
        }
    }
    refs
}

fn text_child_markup(tag: &str, value: &str) -> Result<String> {
    if value.is_empty() {
        Ok(format!("<{tag}/>"))
    } else {
        Ok(format!("<{tag}>{}</{tag}>", escape_xml_text(value)?))
    }
}

fn interlock_monitor_markup(values: &InterlockMonitorValues) -> Result<String> {
    let mut markup = String::from("<interlock-monitor");
    push_string_attr(
        &mut markup,
        "interlock-type",
        values.interlock_type.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "interlock-axis1-id",
        values.interlock_axis1_id.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "interlock-axis2-id",
        values.interlock_axis2_id.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "interlock-axis3-id",
        values.interlock_axis3_id.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "interlock-axis4-id",
        values.interlock_axis4_id.as_deref(),
    )?;
    push_f64_attr(
        &mut markup,
        "confirmation-good-min",
        values.confirmation_good_min,
    );
    push_f64_attr(
        &mut markup,
        "confirmation-good-max",
        values.confirmation_good_max,
    );
    push_bool_attr(
        &mut markup,
        "confirmation-by-regex",
        values.confirmation_by_regex,
    );
    push_string_attr(
        &mut markup,
        "conditional-actuator-id",
        values.conditional_actuator_id.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "conditional-actuator-state",
        values.conditional_actuator_state.as_deref(),
    )?;
    push_f64_attr(
        &mut markup,
        "conditional-speed-min",
        values.conditional_speed_min,
    );
    push_f64_attr(
        &mut markup,
        "conditional-speed-max",
        values.conditional_speed_max,
    );
    if let Some(pattern) = &values.confirmation_pattern {
        markup.push('>');
        markup.push_str(&text_child_markup("confirmation-pattern", pattern)?);
        markup.push_str("</interlock-monitor>");
    } else {
        markup.push_str("/>");
    }
    Ok(markup)
}

fn actuator_profiles_markup(values: &ActuatorProfilesEdit) -> Result<String> {
    let mut markup = String::from("<actuator-profiles");
    for (index, id) in values.actuator_ids.iter().enumerate() {
        if let Some(id) = id {
            push_string_attr(&mut markup, &format!("actuator{}-id", index + 1), Some(id))?;
        }
    }
    if values.profiles.is_empty() {
        markup.push_str("/>");
        return Ok(markup);
    }
    markup.push_str("><profiles>");
    for profile in &values.profiles {
        let mut profile_markup =
            format!("<profile name=\"{}\"", escape_xml_attribute(&profile.name)?);
        if profile.default_on {
            profile_markup.push_str(" default-on=\"true\"");
        }
        if profile.default_off {
            profile_markup.push_str(" default-off=\"true\"");
        }
        let profile_values = (1..=6)
            .filter_map(|number| profile.value(number).map(|value| (number, value)))
            .collect::<Vec<_>>();
        if profile_values.is_empty() {
            profile_markup.push_str("/>");
        } else {
            profile_markup.push('>');
            for (number, value) in profile_values {
                let tag = format!("value{number}");
                let mut value_markup = format!("<{tag}");
                if let Some(class_name) = &value.class_name {
                    push_string_attr(&mut value_markup, "class", Some(class_name))?;
                }
                if value.value.is_empty() {
                    value_markup.push_str("/>");
                } else {
                    value_markup.push('>');
                    value_markup.push_str(&escape_xml_text(&value.value)?);
                    value_markup.push_str(&format!("</{tag}>"));
                }
                profile_markup.push_str(&value_markup);
            }
            profile_markup.push_str("</profile>");
        }
        markup.push_str(&profile_markup);
    }
    markup.push_str("</profiles></actuator-profiles>");
    Ok(markup)
}

fn actuator_markup(values: &ActuatorValues) -> Result<String> {
    let mut markup = format!(
        "<actuator class=\"{}\" id=\"{}\"",
        escape_xml_attribute(&values.class_name)?,
        escape_xml_attribute(&values.id)?
    );
    push_string_attr(&mut markup, "name", values.name.as_deref())?;
    push_string_attr(&mut markup, "value-type", values.value_type.as_deref())?;
    push_bool_attr(
        &mut markup,
        "value-type-confirmed",
        values.value_type_confirmed,
    );
    push_f64_attr(&mut markup, "default-on-double", values.default_on_double);
    push_string_attr(
        &mut markup,
        "default-on-string",
        values.default_on_string.as_deref(),
    )?;
    push_f64_attr(&mut markup, "default-off-double", values.default_off_double);
    push_string_attr(
        &mut markup,
        "default-off-string",
        values.default_off_string.as_deref(),
    )?;
    push_bool_attr(&mut markup, "interlock-actuator", values.interlock_actuator);
    push_string_attr(&mut markup, "driver-id", values.driver_id.as_deref())?;
    push_num_attr(&mut markup, "index", values.index);
    push_bool_attr(
        &mut markup,
        "coordinated-before-actuate",
        values.coordinated_before_actuate,
    );
    push_bool_attr(
        &mut markup,
        "coordinated-after-actuate",
        values.coordinated_after_actuate,
    );
    push_bool_attr(
        &mut markup,
        "coordinated-before-read",
        values.coordinated_before_read,
    );
    push_string_attr(
        &mut markup,
        "coordinated-before-actuate-enum",
        values.coordinated_before_actuate_enum.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "coordinated-after-actuate-enum",
        values.coordinated_after_actuate_enum.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "coordinated-before-read-enum",
        values.coordinated_before_read_enum.as_deref(),
    )?;
    push_string_attr(&mut markup, "axis-X-id", values.axis_x_id.as_deref())?;
    push_string_attr(&mut markup, "axis-Y-id", values.axis_y_id.as_deref())?;
    push_string_attr(&mut markup, "axis-Z-id", values.axis_z_id.as_deref())?;
    push_string_attr(
        &mut markup,
        "axis-rotation-id",
        values.axis_rotation_id.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "enabled-actuation",
        values.enabled_actuation.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "homed-actuation",
        values.homed_actuation.as_deref(),
    )?;
    push_string_attr(
        &mut markup,
        "disabled-actuation",
        values.disabled_actuation.as_deref(),
    )?;
    let settings = &values.settings;
    push_f64_attr(&mut markup, "a", settings.thermistor_a);
    push_f64_attr(&mut markup, "b", settings.thermistor_b);
    push_f64_attr(&mut markup, "c", settings.thermistor_c);
    push_f64_attr(&mut markup, "adc-max", settings.thermistor_adc_max);
    push_f64_attr(&mut markup, "v-ref", settings.thermistor_v_ref);
    push_f64_attr(&mut markup, "r1", settings.thermistor_r1);
    push_f64_attr(&mut markup, "r2", settings.thermistor_r2);
    push_f64_attr(&mut markup, "scale", settings.thermistor_scale);
    push_f64_attr(&mut markup, "offset", settings.thermistor_offset);
    let mut children = Vec::new();
    if let Some(location) = &values.head_offsets {
        children.push(feeder_location_markup("head-offsets", location)?);
    }
    if let Some(safe_z) = values.safe_z {
        children.push(length_markup("safe-z", safe_z)?);
    }
    for (tag, value) in [
        ("on-url", &settings.http_on_url),
        ("off-url", &settings.http_off_url),
        ("param-url", &settings.http_param_url),
        ("read-url", &settings.http_read_url),
        ("regex", &settings.http_regex),
        ("script-name", &settings.script_name),
    ] {
        if let Some(value) = value {
            children.push(text_child_markup(tag, value)?);
        }
    }
    if let Some(interlock) = &settings.interlock_monitor {
        children.push(interlock_monitor_markup(interlock)?);
    }
    if let Some(profiles) = &settings.actuator_profiles {
        children.push(actuator_profiles_markup(profiles)?);
    }
    if children.is_empty() {
        markup.push_str("/>");
    } else {
        markup.push('>');
        markup.push_str(&children.concat());
        markup.push_str("</actuator>");
    }
    Ok(markup)
}

/// User-editable fields of one `<signaler>` entry in `machine.xml`.
#[derive(Clone, Debug, PartialEq)]
pub struct SignalerValues {
    pub id: String,
    pub name: Option<String>,
    pub class_name: String,
    pub actuator_id: Option<String>,
    pub job_state: Option<String>,
    pub enable_error_sound: Option<bool>,
    pub enable_finished_sound: Option<bool>,
}

impl SignalerValues {
    pub fn default_for_class(id: impl Into<String>, class_name: &str) -> Self {
        let class_name = canonical_signaler_class(class_name.trim());
        let mut values = Self {
            id: id.into(),
            name: None,
            class_name,
            actuator_id: None,
            job_state: None,
            enable_error_sound: None,
            enable_finished_sound: None,
        };
        if motion_short_class(&values.class_name) == "SoundSignaler" {
            values.enable_error_sound = Some(false);
            values.enable_finished_sound = Some(false);
        }
        values
    }

    pub fn class_short_name(&self) -> &str {
        motion_short_class(&self.class_name)
    }

    pub fn validate(&self) -> Result<()> {
        validate_identifier("signaler", &self.id)?;
        if let Some(name) = &self.name {
            ensure_no_control_characters("signaler name", name)?;
        }
        validate_motion_class(
            "signaler",
            &self.class_name,
            &["ActuatorSignaler", "SoundSignaler", "Neoden4Signaler"],
        )?;
        if let Some(actuator_id) = &self.actuator_id {
            ensure!(
                !actuator_id.trim().is_empty() && actuator_id.trim() == actuator_id,
                "signaler actuator-id must be non-empty without surrounding whitespace"
            );
            ensure_no_control_characters("signaler actuator-id", actuator_id)?;
        }
        validate_choice(
            "signaler job-state",
            &self.job_state,
            &["STOPPED", "RUNNING", "ERROR", "FINISHED"],
        )?;
        Ok(())
    }

    pub fn from_xml(source: &str, id: &str) -> Result<Self> {
        let doc = Document::parse(source).context("parsing machine.xml")?;
        let root = doc.root_element();
        ensure!(
            root.has_tag_name("openpnp-machine"),
            "machine.xml: expected <openpnp-machine>, found <{}>",
            root.tag_name().name()
        );
        let machine = xml::child(root, "machine").context("missing <machine> element")?;
        let signalers = xml::child(machine, "signalers").context("missing <signalers> element")?;
        let entry = find_single_motion_entry(signalers, "signaler", id)?;
        Self::from_node(entry)
    }

    fn from_node(node: Element<'_, '_>) -> Result<Self> {
        Ok(Self {
            id: xml::required(node, "id")?.trim().to_owned(),
            name: optional_alias_string_attr(node, &["name"]),
            class_name: node
                .attribute("class")
                .map(str::trim)
                .unwrap_or_default()
                .to_owned(),
            actuator_id: optional_alias_string_attr(node, &["actuator-id", "actuatorId"]),
            job_state: enum_attr(node, &["job-state", "jobState"]),
            enable_error_sound: optional_alias_bool_attr(
                node,
                &["enable-error-sound", "enableErrorSound"],
            )?,
            enable_finished_sound: optional_alias_bool_attr(
                node,
                &["enable-finished-sound", "enableFinishedSound"],
            )?,
        })
    }
}

/// List all saved `<signaler>` entries from complete `machine.xml` content.
pub fn signaler_values_xml(source: &str) -> Result<Vec<SignalerValues>> {
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let Some(signalers) = xml::child(machine, "signalers") else {
        return Ok(Vec::new());
    };
    let mut values = Vec::new();
    let mut ids = HashSet::new();
    for entry in signalers
        .children()
        .filter(|node| node.is_element() && node.has_tag_name("signaler"))
    {
        let id = xml::required(entry, "id")?.trim().to_owned();
        ensure!(ids.insert(id.clone()), "duplicate signaler ID {id:?}");
        values.push(
            SignalerValues::from_node(entry).with_context(|| format!("reading signaler {id:?}"))?,
        );
    }
    Ok(values)
}

/// List all saved `<signaler>` entries from a `machine.xml` file.
pub fn signaler_values_file(machine_xml: impl AsRef<Path>) -> Result<Vec<SignalerValues>> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    signaler_values_xml(&source).with_context(|| format!("reading {}", path.display()))
}

/// Add a `<signaler>` entry to `machine.xml` content without touching other markup.
pub fn add_signaler_xml(source: &str, values: &SignalerValues) -> Result<String> {
    values.validate()?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    if let Some(signalers) = xml::child(machine, "signalers") {
        for entry in signalers
            .children()
            .filter(|node| node.is_element() && node.has_tag_name("signaler"))
        {
            if entry.attribute("id") == Some(values.id.as_str()) {
                bail!("duplicate signaler ID {:?}", values.id);
            }
        }
    }
    let markup = signaler_markup(values)?;
    let mut edits = Vec::new();
    match xml::child(machine, "signalers") {
        Some(signalers) => append_children(source, signalers, vec![markup], &mut edits)?,
        None => append_children(
            source,
            machine,
            vec![format!("<signalers>{markup}</signalers>")],
            &mut edits,
        )?,
    }
    let updated = apply_edits(source, edits)?;
    signaler_values_xml(&updated)?;
    Ok(updated)
}

/// Update an existing `<signaler>` entry in `machine.xml` content losslessly.
pub fn update_signaler_xml(source: &str, values: &SignalerValues) -> Result<String> {
    values.validate()?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let signalers = xml::child(machine, "signalers").context("missing <signalers> element")?;
    let entry = find_single_motion_entry(signalers, "signaler", &values.id)?;
    let existing = SignalerValues::from_node(entry)
        .with_context(|| format!("reading signaler {:?}", values.id))?;
    let mut edits = Vec::new();
    if existing.class_name != values.class_name {
        update_attribute(source, entry, "class", Some(&values.class_name), &mut edits)?;
    }
    apply_optional_alias_string_attr(
        source,
        entry,
        &["name"],
        "name",
        &existing.name,
        &values.name,
        &mut edits,
    )?;
    apply_optional_alias_string_attr(
        source,
        entry,
        &["actuator-id", "actuatorId"],
        "actuator-id",
        &existing.actuator_id,
        &values.actuator_id,
        &mut edits,
    )?;
    apply_optional_alias_string_attr(
        source,
        entry,
        &["job-state", "jobState"],
        "job-state",
        &existing.job_state,
        &values.job_state,
        &mut edits,
    )?;
    apply_optional_alias_bool_attr(
        source,
        entry,
        &["enable-error-sound", "enableErrorSound"],
        "enable-error-sound",
        &existing.enable_error_sound,
        &values.enable_error_sound,
        &mut edits,
    )?;
    apply_optional_alias_bool_attr(
        source,
        entry,
        &["enable-finished-sound", "enableFinishedSound"],
        "enable-finished-sound",
        &existing.enable_finished_sound,
        &values.enable_finished_sound,
        &mut edits,
    )?;
    let updated = apply_edits(source, edits)?;
    signaler_values_xml(&updated)?;
    Ok(updated)
}

/// Remove one `<signaler>` entry from `machine.xml` content.
pub fn remove_signaler_xml(source: &str, id: &str) -> Result<String> {
    validate_identifier("signaler", id)?;
    let doc = Document::parse(source).context("parsing machine.xml")?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("openpnp-machine"),
        "machine.xml: expected <openpnp-machine>, found <{}>",
        root.tag_name().name()
    );
    let machine = xml::child(root, "machine").context("missing <machine> element")?;
    let signalers = xml::child(machine, "signalers").context("missing <signalers> element")?;
    let entry = find_single_motion_entry(signalers, "signaler", id)?;
    let edits = vec![Edit {
        range: removable_line_range(source, entry),
        replacement: String::new(),
    }];
    let updated = apply_edits(source, edits)?;
    signaler_values_xml(&updated)?;
    Ok(updated)
}

fn signaler_markup(values: &SignalerValues) -> Result<String> {
    let mut markup = format!(
        "<signaler class=\"{}\" id=\"{}\"",
        escape_xml_attribute(&values.class_name)?,
        escape_xml_attribute(&values.id)?
    );
    push_string_attr(&mut markup, "name", values.name.as_deref())?;
    push_string_attr(&mut markup, "actuator-id", values.actuator_id.as_deref())?;
    push_string_attr(&mut markup, "job-state", values.job_state.as_deref())?;
    push_bool_attr(&mut markup, "enable-error-sound", values.enable_error_sound);
    push_bool_attr(
        &mut markup,
        "enable-finished-sound",
        values.enable_finished_sound,
    );
    markup.push_str("/>");
    Ok(markup)
}

/// Add a signaler to an existing `machine.xml` file and save atomically.
pub fn add_signaler(machine_xml: impl AsRef<Path>, values: &SignalerValues) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated =
        add_signaler_xml(&source, values).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Update an existing signaler in `machine.xml` and save atomically.
pub fn update_signaler(machine_xml: impl AsRef<Path>, values: &SignalerValues) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated = update_signaler_xml(&source, values)
        .with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

/// Remove an existing signaler from `machine.xml` and save atomically.
pub fn remove_signaler(machine_xml: impl AsRef<Path>, id: &str) -> Result<()> {
    let path = machine_xml.as_ref();
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let updated =
        remove_signaler_xml(&source, id).with_context(|| format!("editing {}", path.display()))?;
    write_configuration_xml(path, &updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configuration::Configuration;
    use crate::feeder::FeedOptions;

    fn fixture_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest")
    }

    fn machine_source() -> String {
        fs::read_to_string(fixture_dir().join("machine.xml")).unwrap()
    }

    #[test]
    fn feeder_update_is_lossless_and_round_trips_typed_values() {
        let source = machine_source()
            .replacen(
                "<feeders>",
                "<feeders>\n         <!-- keep feeder comment -->",
                1,
            )
            .replacen(
                "id=\"f0201-1k\"",
                "id=\"f0201-1k\" legacy-extra=\"keep\"",
                1,
            );
        let untouched = r#"         <feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" version="1.1" id="f0402-1k" name="f0402-1k" enabled="true" part-id="R0402-1K" feed-retry-count="3" pick-retry-count="0" feed-options="Normal" actuator-value="0.0" post-pick-actuator-value="0.0" move-before-feed="false" recycle-support="false">
            <location units="Millimeters" x="115.0" y="0.0" z="-10.0" rotation="0.0"/>
         </feeder>"#;
        assert!(source.contains(untouched));
        let mut values = FeederValues::from_xml(&source, "f0201-1k").unwrap();
        assert_eq!(values.class_short_name(), "ReferenceAutoFeeder");
        assert_eq!(values.feed_options, FeedOptions::Normal);
        values.name = Some("Edited \"feeder\"".to_owned());
        values.part_id = Some("R0201-10K".to_owned());
        values.feed_retry_count = 5;
        values.pick_retry_count = 2;
        values.feed_options = FeedOptions::SkipNext;
        values.feed_count = Some(7);
        values.settings.actuator_name = Some("Advance".to_owned());
        values.settings.actuator_value = Some(1.5);
        values.settings.move_before_feed = Some(true);
        values.settings.recycle_support = Some(true);
        values.location = Some(FeederLocation {
            units: LengthUnit::Microns,
            x: 100_250.0,
            y: 1_000.0,
            z: -10_000.0,
            rotation: 45.0,
        });
        let updated = update_feeder_xml(&source, &values).unwrap();
        assert!(updated.contains("<!-- keep feeder comment -->"));
        assert!(updated.contains("legacy-extra=\"keep\""));
        assert!(updated.contains(untouched));
        assert!(updated.contains(r#"name="Edited &quot;feeder&quot;""#));
        assert!(updated.contains(r#"feed-options="SkipNext""#));
        assert!(updated.contains(r#"actuator-name="Advance""#));
        let reread = FeederValues::from_xml(&updated, "f0201-1k").unwrap();
        assert_eq!(reread, values);
        assert_eq!(update_feeder_xml(&updated, &reread).unwrap(), updated);
        let before = fs::read_to_string(fixture_dir().join("machine.xml")).unwrap();
        assert_eq!(before, machine_source());
    }

    #[test]
    fn legacy_one_dot_zero_retries_only_migrate_when_retries_change() {
        let source = machine_source().replacen(
            r#"version="1.1" id="f0201-1k" name="f0201-1k" enabled="true" part-id="R0201-1K" feed-retry-count="3" pick-retry-count="0""#,
            r#"version="1.0" id="f0201-1k" name="f0201-1k" enabled="true" part-id="R0201-1K" retry-count="4""#,
            1,
        );
        let mut values = FeederValues::from_xml(&source, "f0201-1k").unwrap();
        assert_eq!(values.feed_retry_count, 4);
        assert_eq!(values.pick_retry_count, 0);
        assert_eq!(update_feeder_xml(&source, &values).unwrap(), source);
        values.name = Some("Renamed".to_owned());
        let renamed = update_feeder_xml(&source, &values).unwrap();
        assert!(renamed.contains(r#"version="1.0""#));
        assert!(renamed.contains(r#"retry-count="4""#));
        values.feed_retry_count = 5;
        values.pick_retry_count = 2;
        let migrated = update_feeder_xml(&source, &values).unwrap();
        assert!(migrated.contains(r#"version="1.1""#));
        assert!(migrated.contains(r#"feed-retry-count="5""#));
        assert!(migrated.contains(r#"pick-retry-count="2""#));
        assert!(migrated.contains(r#"retry-count="4""#));
        let reread = FeederValues::from_xml(&migrated, "f0201-1k").unwrap();
        assert_eq!(reread, values);
    }

    #[test]
    fn add_edit_delete_round_trips_through_copied_config() {
        let directory = tempfile::tempdir().unwrap();
        for file in ["machine.xml", "parts.xml", "packages.xml"] {
            fs::copy(fixture_dir().join(file), directory.path().join(file)).unwrap();
        }
        let parts_before = fs::read(directory.path().join("parts.xml")).unwrap();
        let packages_before = fs::read(directory.path().join("packages.xml")).unwrap();
        let machine = directory.path().join("machine.xml");
        let source_before = fs::read_to_string(&machine).unwrap();
        let untouched = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" version="1.1" id="f0201-1k""#;
        assert!(source_before.contains(untouched));

        let mut strip = FeederValues::default_for_class("NEW-STRIP", "ReferenceStripFeeder");
        strip.part_id = Some("R0805-1K".to_owned());
        strip.settings.part_pitch = Some(Length::new(2.0, LengthUnit::Millimeters));
        strip.settings.tape_width = Some(Length::new(8.0, LengthUnit::Millimeters));
        strip.location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 20.0,
            y: 30.0,
            z: -5.0,
            rotation: 0.0,
        });
        add_feeder(&machine, &strip).unwrap();
        let configuration = Configuration::load(directory.path()).unwrap();
        assert!(
            configuration
                .feeder_ids()
                .any(|(part, feeder)| part == "R0805-1K" && feeder == "NEW-STRIP")
        );
        let updated = fs::read_to_string(&machine).unwrap();
        assert!(updated.contains(untouched));
        assert!(updated.contains(r#"id="NEW-STRIP""#));
        assert!(updated.contains("<reference-hole-location"));
        assert!(updated.contains("<last-hole-location"));
        assert_eq!(
            fs::read(directory.path().join("parts.xml")).unwrap(),
            parts_before
        );
        assert_eq!(
            fs::read(directory.path().join("packages.xml")).unwrap(),
            packages_before
        );

        let mut read = FeederValues::from_xml(&updated, "NEW-STRIP").unwrap();
        assert_eq!(
            read.settings.part_pitch,
            Some(Length::new(2.0, LengthUnit::Millimeters))
        );
        read.enabled = false;
        read.name = Some("Edited strip".to_owned());
        read.feed_retry_count = 4;
        read.settings.tape_type = Some("BlackPaper".to_owned());
        update_feeder(&machine, &read).unwrap();
        let updated = fs::read_to_string(&machine).unwrap();
        assert!(updated.contains(r#"name="Edited strip""#));
        assert!(updated.contains(untouched));
        let configuration = Configuration::load(directory.path()).unwrap();
        assert!(
            !configuration
                .feeder_ids()
                .any(|(_, feeder)| feeder == "NEW-STRIP")
        );

        let packaged = feeder_values_file(&machine).unwrap();
        let stored = packaged
            .iter()
            .find(|values| values.id == "NEW-STRIP")
            .unwrap();
        assert_eq!(stored.feed_retry_count, 4);
        assert_eq!(stored.settings.tape_type.as_deref(), Some("BlackPaper"));
        assert!(!stored.enabled);

        remove_feeder(&machine, "NEW-STRIP").unwrap();
        let final_xml = fs::read_to_string(&machine).unwrap();
        assert!(!final_xml.contains("NEW-STRIP"));
        assert!(final_xml.contains(untouched));
        assert_eq!(
            fs::read(directory.path().join("parts.xml")).unwrap(),
            parts_before
        );
        assert_eq!(
            fs::read(directory.path().join("packages.xml")).unwrap(),
            packages_before
        );
        assert!(
            Configuration::load(directory.path())
                .unwrap()
                .part("R0805-1K")
                .is_some()
        );
        let leftovers: Vec<_> = fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".openpnp-config-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
    }

    #[test]
    fn feeder_edits_preserve_legacy_classes_and_reject_invalid_changes() {
        let source = r#"<openpnp-machine>
  <machine>
    <feeders>
      <feeder class="org.openpnp.machine.reference.feeder.ReferenceDragFeeder" id="F" enabled="false" part-id="P">
        <location units="Millimeters" x="1" y="2" z="-3"/>
        <feed-start-location units="Millimeters" x="4" y="2" z="-3"/>
        <legacy-extra keep="yes"/>
      </feeder>
      <feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="SLOT" enabled="false">
        <location units="Millimeters" x="10" y="0" z="0" rotation="0"/>
      </feeder>
    </feeders>
  </machine>
</openpnp-machine>"#;
        let mut values = FeederValues::from_xml(source, "F").unwrap();
        assert_eq!(
            values.class_name.rsplit('.').next(),
            Some("ReferenceDragFeeder")
        );
        assert_eq!(values.location.unwrap().z, -3.0);
        values.name = Some("Legacy feeder".to_owned());
        values.enabled = false;
        let updated = update_feeder_xml(source, &values).unwrap();
        assert!(updated.contains("ReferenceDragFeeder"));
        assert!(updated.contains("<legacy-extra keep=\"yes\"/>"));
        assert!(updated.contains(r#"name="Legacy feeder""#));
        let reread = FeederValues::from_xml(&updated, "F").unwrap();
        assert_eq!(reread, values);

        let duplicate = FeederValues::default_for_class("F", "ReferenceAutoFeeder");
        assert!(add_feeder_xml(source, &duplicate).is_err());
        let mut invalid = values.clone();
        invalid.name = Some("bad\u{7}name".to_owned());
        assert!(
            invalid
                .validate()
                .unwrap_err()
                .to_string()
                .contains("control character")
        );
        invalid = values.clone();
        invalid.settings.cover_type = Some("UnknownCover".to_owned());
        assert!(
            invalid
                .validate()
                .unwrap_err()
                .to_string()
                .contains("cover-type")
        );
        invalid = values.clone();
        invalid.settings.part_pitch = Some(Length::new(-1.0, LengthUnit::Millimeters));
        assert!(
            invalid
                .validate()
                .unwrap_err()
                .to_string()
                .contains("non-negative")
        );
        invalid = values.clone();
        invalid.feed_options = FeedOptions::Normal;
        invalid.location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: f64::NAN,
            y: 0.0,
            z: 0.0,
            rotation: 0.0,
        });
        assert!(
            invalid
                .validate()
                .unwrap_err()
                .to_string()
                .contains("finite")
        );

        let unknown = FeederValues::default_for_class("MISSING", "ReferenceAutoFeeder");
        assert!(update_feeder_xml(source, &unknown).is_err());
        assert!(remove_feeder_xml(source, "MISSING").is_err());
        let slot_source = source.replace(
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceAutoFeeder" id="SLOT" enabled="false">"#,
            r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder" id="SLOT" enabled="false" feeder-id="F" bank-id="B">"#,
        );
        let error = remove_feeder_xml(&slot_source, "F").unwrap_err();
        assert!(error.to_string().contains("assigned to slot"));
    }

    fn feeder_machine(feeders: &str) -> String {
        format!(
            r#"<openpnp-machine>
   <machine class="org.openpnp.machine.reference.ReferenceMachine">
      <feeders>
{feeders}
      </feeders>
   </machine>
</openpnp-machine>"#
        )
    }

    fn assert_machine_feeders_parse(source: &str) {
        let doc = Document::parse(source).unwrap();
        let machine = xml::child(doc.root_element(), "machine").unwrap();
        for feeds in xml::elements(machine, "feeders") {
            for entry in feeds
                .children()
                .filter(|node| node.is_element() && node.has_tag_name("feeder"))
            {
                let id = xml::required(entry, "id").unwrap();
                crate::feeder::Feeder::parse(entry, id).unwrap();
            }
        }
    }

    #[test]
    fn drag_and_lever_fields_update_losslessly() {
        let drag = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceDragFeeder" version="1.1" id="DRAG" name="Drag" enabled="true" part-id="P" feed-retry-count="3" pick-retry-count="2" feed-options="Normal" actuator-name="Advance" peel-off-actuator-name="Peel">
   <location units="Millimeters" x="30" y="35" z="-11"/>
   <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
   <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
   <part-pitch value="4" units="Millimeters"/>
   <feed-speed>1.5</feed-speed>
   <backoff-distance value="1" units="Millimeters"/>
   <vision enabled="false" template-image-name="tmpl.png"/>
   <!-- keep drag comment -->
</feeder>"#;
        let source = feeder_machine(drag);
        assert_machine_feeders_parse(&source);
        let mut values = FeederValues::from_xml(&source, "DRAG").unwrap();
        assert_eq!(values.settings.actuator_name.as_deref(), Some("Advance"));
        assert_eq!(
            values.settings.peel_off_actuator_name.as_deref(),
            Some("Peel")
        );
        assert_eq!(values.settings.feed_speed, Some(1.5));
        assert_eq!(values.settings.feed_start_location.unwrap().x, 10.0);
        assert_eq!(values.settings.feed_end_location.unwrap().x, 14.0);
        assert_eq!(
            values.settings.backoff_distance.unwrap(),
            Length::new(1.0, LengthUnit::Millimeters)
        );
        assert_eq!(values.settings.drag_vision_enabled, Some(false));
        assert_eq!(
            values.settings.vision_template_image_name.as_deref(),
            Some("tmpl.png")
        );
        assert_eq!(update_feeder_xml(&source, &values).unwrap(), source);

        values.settings.actuator_name = Some("Advance2".to_owned());
        values.settings.peel_off_actuator_name = Some("Peel2".to_owned());
        values.settings.feed_speed = Some(2.0);
        values.settings.feed_start_location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 11.0,
            y: 21.0,
            z: -10.0,
            rotation: 0.0,
        });
        values.settings.feed_end_location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 15.0,
            y: 21.0,
            z: -10.0,
            rotation: 0.0,
        });
        values.settings.backoff_distance = Some(Length::new(2.0, LengthUnit::Millimeters));
        values.settings.drag_vision_enabled = Some(true);
        values.settings.vision_template_image_name = Some("new.png".to_owned());
        let updated = update_feeder_xml(&source, &values).unwrap();
        assert!(updated.contains("<!-- keep drag comment -->"));
        assert!(updated.contains("<feed-speed>2</feed-speed>"));
        assert!(updated.contains("<vision enabled=\"true\" template-image-name=\"new.png\"/>"));
        assert!(updated.contains(r#"actuator-name="Advance2""#));
        assert!(updated.contains(r#"peel-off-actuator-name="Peel2""#));
        assert_eq!(FeederValues::from_xml(&updated, "DRAG").unwrap(), values);
        assert_eq!(update_feeder_xml(&updated, &values).unwrap(), updated);
        assert_machine_feeders_parse(&updated);

        let lever = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceLeverFeeder" version="1.1" id="LEVER" enabled="true" part-id="P" actuator-name="Advance">
   <location units="Millimeters" x="30" y="35" z="-11"/>
   <feed-start-location units="Millimeters" x="10" y="20" z="-10"/>
   <feed-end-location units="Millimeters" x="14" y="20" z="-10"/>
   <part-pitch value="4" units="Millimeters"/>
   <feed-speed>1.0</feed-speed>
   <vision enabled="false"/>
</feeder>"#;
        let source = feeder_machine(lever);
        let mut values = FeederValues::from_xml(&source, "LEVER").unwrap();
        assert_eq!(update_feeder_xml(&source, &values).unwrap(), source);
        values.settings.feed_speed = Some(1.25);
        values.settings.feed_end_location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 16.0,
            y: 20.0,
            z: -10.0,
            rotation: 0.0,
        });
        let updated = update_feeder_xml(&source, &values).unwrap();
        assert_eq!(FeederValues::from_xml(&updated, "LEVER").unwrap(), values);
        assert_machine_feeders_parse(&updated);
    }

    #[test]
    fn strip_and_push_pull_fields_update_losslessly() {
        let strip = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferenceStripFeeder" version="1.1" id="STRIP" enabled="true" part-id="P" feed-count="2" max-feed-count="50" standard-eia-481="true" vision-enabled="true" tape-type="WhitePaper">
   <location units="Millimeters" x="10" y="20" z="-5" rotation="0"/>
   <reference-hole-location units="Millimeters" x="10" y="20" z="-5"/>
   <last-hole-location units="Millimeters" x="10" y="0" z="-5"/>
   <part-pitch value="4" units="Millimeters"/>
   <tape-width value="8" units="Millimeters"/>
   <reference-hole-to-part-linear value="2" units="Millimeters"/>
   <extrapolation-distance value="4" units="Millimeters"/>
   <parallax-diameter value="1" units="Millimeters"/>
   <parallax-angle>10</parallax-angle>
   <!-- keep pipeline -->
   <pipeline><stages><cv-stage class="example.Stage" name="keep"/></stages></pipeline>
</feeder>"#;
        let source = feeder_machine(strip);
        assert_machine_feeders_parse(&source);
        let mut values = FeederValues::from_xml(&source, "STRIP").unwrap();
        assert_eq!(values.settings.max_feed_count, Some(50));
        assert_eq!(values.settings.standard_eia_481, Some(true));
        assert_eq!(values.settings.reference_hole_location.unwrap().y, 20.0);
        assert_eq!(values.settings.last_hole_location.unwrap().y, 0.0);
        assert_eq!(
            values.settings.reference_hole_to_part_linear.unwrap(),
            Length::new(2.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            values.settings.extrapolation_distance.unwrap(),
            Length::new(4.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            values.settings.parallax_diameter.unwrap(),
            Length::new(1.0, LengthUnit::Millimeters)
        );
        assert_eq!(values.settings.parallax_angle, Some(10.0));
        assert_eq!(update_feeder_xml(&source, &values).unwrap(), source);

        values.settings.reference_hole_location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 11.0,
            y: 20.0,
            z: -5.0,
            rotation: 0.0,
        });
        values.settings.last_hole_location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 11.0,
            y: -1.0,
            z: -5.0,
            rotation: 0.0,
        });
        values.settings.reference_hole_to_part_linear =
            Some(Length::new(2.5, LengthUnit::Millimeters));
        values.settings.max_feed_count = Some(40);
        values.settings.extrapolation_distance = Some(Length::new(5.0, LengthUnit::Millimeters));
        values.settings.parallax_diameter = Some(Length::new(1.5, LengthUnit::Millimeters));
        values.settings.parallax_angle = Some(12.0);
        values.settings.standard_eia_481 = Some(false);
        let updated = update_feeder_xml(&source, &values).unwrap();
        assert!(updated.contains("<!-- keep pipeline -->"));
        assert!(updated.contains(r#"<cv-stage class="example.Stage" name="keep"/>"#));
        assert!(updated.contains(r#"max-feed-count="40""#));
        assert!(updated.contains(r#"standard-eia-481="false""#));
        assert!(updated.contains("<parallax-angle>12</parallax-angle>"));
        assert_eq!(FeederValues::from_xml(&updated, "STRIP").unwrap(), values);
        assert_eq!(update_feeder_xml(&updated, &values).unwrap(), updated);
        assert_machine_feeders_parse(&updated);

        let push_pull = r#"<feeder class="org.openpnp.machine.reference.feeder.ReferencePushPullFeeder" version="1.1" id="PP" enabled="true" part-id="P" actuator-name="Push" peel-off-actuator-name="Peel" feed-multiplier="2" feed-count="0" calibration-trigger="UntilConfident">
   <location units="Millimeters" x="30" y="35" z="-3"/>
   <hole-1-location units="Millimeters" x="0" y="0" z="-3"/>
   <hole-2-location units="Millimeters" x="0" y="4" z="-3"/>
   <feed-start-location units="Millimeters" x="10" y="20" z="-3"/>
   <feed-mid-1-location units="Millimeters" x="12" y="20" z="-3"/>
   <feed-mid-2-location units="Millimeters" x="14" y="20" z="-3"/>
   <feed-mid-3-location units="Millimeters" x="16" y="20" z="-3"/>
   <feed-end-location units="Millimeters" x="18" y="20" z="-3"/>
   <part-pitch value="4" units="Millimeters"/>
   <feed-pitch value="2" units="Millimeters"/>
   <feed-speed-push-1>1.0</feed-speed-push-1>
   <!-- keep push-pull markup -->
</feeder>"#;
        let source = feeder_machine(push_pull);
        assert_machine_feeders_parse(&source);
        let mut values = FeederValues::from_xml(&source, "PP").unwrap();
        assert_eq!(values.settings.actuator_name.as_deref(), Some("Push"));
        assert_eq!(
            values.settings.peel_off_actuator_name.as_deref(),
            Some("Peel")
        );
        assert_eq!(
            values.settings.calibration_trigger.as_deref(),
            Some("UntilConfident")
        );
        assert_eq!(values.settings.hole1_location.unwrap().y, 0.0);
        assert_eq!(values.settings.hole2_location.unwrap().y, 4.0);
        assert_eq!(values.settings.feed_mid2_location.unwrap().x, 14.0);
        assert_eq!(values.settings.feed_end_location.unwrap().x, 18.0);
        assert_eq!(update_feeder_xml(&source, &values).unwrap(), source);

        values.settings.calibration_trigger = Some("None".to_owned());
        values.settings.feed_mid2_location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 15.0,
            y: 21.0,
            z: -3.0,
            rotation: 0.0,
        });
        values.settings.hole2_location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 1.0,
            y: 5.0,
            z: -3.0,
            rotation: 0.0,
        });
        values.settings.feed_pitch = Some(Length::new(3.0, LengthUnit::Millimeters));
        values.settings.feed_multiplier = Some(3);
        let updated = update_feeder_xml(&source, &values).unwrap();
        assert!(updated.contains("<!-- keep push-pull markup -->"));
        assert!(updated.contains(r#"calibration-trigger="None""#));
        assert!(updated.contains(r#"feed-multiplier="3""#));
        assert_eq!(FeederValues::from_xml(&updated, "PP").unwrap(), values);
        assert_eq!(update_feeder_xml(&updated, &values).unwrap(), updated);
        assert_machine_feeders_parse(&updated);
    }

    #[test]
    fn blinds_tray_photon_and_heap_fields_update_losslessly() {
        let entries = r#"<feeder class="org.openpnp.machine.reference.feeder.BlindsFeeder" version="1.1" id="BL" enabled="true" part-id="P" feed-count="1" vision-enabled="true" cover-type="BlindsCover" cover-actuation="OpenOnJobStart" feeder-no="1" feeders-total="2" feeder-group-name="Array" pocket-count="10" first-pocket="1" last-pocket="10" push-speed="0.2" normalize="true">
   <location units="Millimeters" x="1" y="2" z="-3" rotation="0"/>
   <fiducial-1-location units="Millimeters" x="0" y="0" z="-3" rotation="0"/>
   <fiducial-2-location units="Millimeters" x="4" y="0" z="-3" rotation="0"/>
   <fiducial-3-location units="Millimeters" x="0" y="4" z="-3" rotation="0"/>
   <tape-length value="40" units="Millimeters"/>
   <feeder-extent value="8" units="Millimeters"/>
   <pocket-centerline value="1" units="Millimeters"/>
   <pocket-pitch value="4" units="Millimeters"/>
   <pocket-size value="2" units="Millimeters"/>
   <sprocket-pitch value="4" units="Millimeters"/>
   <edge-open-distance value="2" units="Millimeters"/>
   <edge-closed-distance value="2" units="Millimeters"/>
   <push-z-offset value="0.25" units="Millimeters"/>
   <!-- keep blinds pipeline -->
   <pipeline><stages><cv-stage class="example.Blinds" name="keep"/></stages></pipeline>
</feeder>
<feeder class="org.openpnp.machine.reference.feeder.ReferenceTrayFeeder" version="1.1" id="TRAY" enabled="true" part-id="P" feed-count="1" tray-count-x="3" tray-count-y="2">
   <location units="Millimeters" x="30" y="35" z="-10" rotation="0"/>
   <offsets units="Millimeters" x="10" y="0"/>
</feeder>
<feeder class="org.openpnp.machine.reference.feeder.ReferenceRotatedTrayFeeder" version="1.1" id="ROT" enabled="true" part-id="P" feed-count="0" tray-count-cols="2" tray-count-rows="3" component-rotation-in-tray="45">
   <location units="Millimeters" x="40" y="45" z="-10" rotation="0"/>
   <offsets units="Millimeters" x="5" y="10"/>
</feeder>
<feeder class="org.openpnp.machine.photon.PhotonFeeder" version="1.1" id="PH" enabled="true" part-id="P" hardwareId="AABBCCDD" partPitch="8" moveWhileFeeding="false" feed-options="SkipNext">
   <location units="Millimeters" x="50" y="55" z="-10" rotation="0"/>
   <offset units="Millimeters" x="1" y="1" z="0" rotation="45"/>
</feeder>
<feeder class="org.openpnp.machine.reference.feeder.ReferenceHeapFeeder" version="1.1" id="HEAP" enabled="true" part-id="P" dropBoxId="BOX" boxDepth="-18.5" lastFeedDepth="2.25" throwAwayDropBoxContentAfterFailedFeeds="4" requiredVacuumDifference="80">
   <location units="Millimeters" x="1" y="2" z="-3" rotation="15"/>
   <way1 units="Millimeters" x="4" y="5" z="0" rotation="0"/>
   <way2 units="Millimeters" x="6" y="7" z="0" rotation="0"/>
   <way3 units="Millimeters" x="8" y="9" z="0" rotation="0"/>
   <pokeForParts>true</pokeForParts>
</feeder>"#;
        let source = feeder_machine(entries);
        assert_machine_feeders_parse(&source);

        let mut blinds = FeederValues::from_xml(&source, "BL").unwrap();
        assert_eq!(blinds.settings.fiducial1_location.unwrap().x, 0.0);
        assert_eq!(blinds.settings.fiducial2_location.unwrap().x, 4.0);
        assert_eq!(
            blinds.settings.tape_length.unwrap(),
            Length::new(40.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            blinds.settings.feeder_extent.unwrap(),
            Length::new(8.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            blinds.settings.pocket_centerline.unwrap(),
            Length::new(1.0, LengthUnit::Millimeters)
        );
        assert_eq!(
            blinds.settings.sprocket_pitch.unwrap(),
            Length::new(4.0, LengthUnit::Millimeters)
        );
        assert_eq!(blinds.settings.push_speed, Some(0.2));
        assert_eq!(blinds.settings.feeder_no, Some(1));
        assert_eq!(blinds.settings.feeders_total, Some(2));
        assert_eq!(blinds.settings.feeder_group_name.as_deref(), Some("Array"));
        assert_eq!(blinds.settings.normalize, Some(true));
        assert_eq!(update_feeder_xml(&source, &blinds).unwrap(), source);
        blinds.settings.push_speed = Some(0.3);
        blinds.settings.push_z_offset = Some(Length::new(0.5, LengthUnit::Millimeters));
        blinds.settings.edge_open_distance = Some(Length::new(3.0, LengthUnit::Millimeters));
        blinds.settings.fiducial3_location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 0.5,
            y: 4.5,
            z: -3.0,
            rotation: 0.0,
        });
        blinds.settings.feeder_group_name = Some("Array2".to_owned());
        blinds.settings.normalize = Some(false);
        let updated = update_feeder_xml(&source, &blinds).unwrap();
        assert!(updated.contains("<!-- keep blinds pipeline -->"));
        assert!(updated.contains(r#"<cv-stage class="example.Blinds" name="keep"/>"#));
        assert!(updated.contains(r#"push-speed="0.3""#));
        assert!(updated.contains(r#"feeder-group-name="Array2""#));
        assert!(updated.contains(r#"normalize="false""#));
        assert_eq!(FeederValues::from_xml(&updated, "BL").unwrap(), blinds);
        assert_eq!(update_feeder_xml(&updated, &blinds).unwrap(), updated);
        assert_machine_feeders_parse(&updated);

        let mut tray = FeederValues::from_xml(&source, "TRAY").unwrap();
        assert_eq!(tray.settings.tray_count_x, Some(3));
        assert_eq!(tray.settings.tray_count_y, Some(2));
        assert_eq!(tray.settings.tray_offsets.unwrap().x, 10.0);
        assert_eq!(update_feeder_xml(&source, &tray).unwrap(), source);
        tray.settings.tray_offsets = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 12.0,
            y: 1.0,
            z: 0.0,
            rotation: 0.0,
        });
        tray.settings.tray_count_y = Some(4);
        let updated = update_feeder_xml(&source, &tray).unwrap();
        assert_eq!(FeederValues::from_xml(&updated, "TRAY").unwrap(), tray);
        assert_machine_feeders_parse(&updated);

        let mut rotated = FeederValues::from_xml(&source, "ROT").unwrap();
        assert_eq!(rotated.settings.tray_count_x, Some(2));
        assert_eq!(rotated.settings.component_rotation_in_tray, Some(45.0));
        assert_eq!(update_feeder_xml(&source, &rotated).unwrap(), source);
        rotated.settings.component_rotation_in_tray = Some(30.0);
        let updated = update_feeder_xml(&source, &rotated).unwrap();
        assert!(updated.contains(r#"component-rotation-in-tray="30""#));
        assert_eq!(FeederValues::from_xml(&updated, "ROT").unwrap(), rotated);

        let mut photon = FeederValues::from_xml(&source, "PH").unwrap();
        assert_eq!(
            photon.settings.photon_hardware_id.as_deref(),
            Some("AABBCCDD")
        );
        assert_eq!(photon.settings.photon_part_pitch, Some(8));
        assert_eq!(photon.settings.move_while_feeding, Some(false));
        assert_eq!(photon.settings.photon_offset.unwrap().rotation, 45.0);
        assert_eq!(update_feeder_xml(&source, &photon).unwrap(), source);
        photon.settings.photon_hardware_id = Some("11223344".to_owned());
        photon.settings.photon_part_pitch = Some(2);
        photon.settings.move_while_feeding = Some(true);
        photon.settings.photon_offset = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 2.0,
            y: 3.0,
            z: 0.0,
            rotation: 90.0,
        });
        let updated = update_feeder_xml(&source, &photon).unwrap();
        assert!(updated.contains(r#"hardwareId="11223344""#));
        assert!(updated.contains(r#"partPitch="2""#));
        assert!(updated.contains(r#"moveWhileFeeding="true""#));
        assert_eq!(FeederValues::from_xml(&updated, "PH").unwrap(), photon);
        assert_eq!(update_feeder_xml(&updated, &photon).unwrap(), updated);
        assert_machine_feeders_parse(&updated);

        let mut heap = FeederValues::from_xml(&source, "HEAP").unwrap();
        assert_eq!(heap.settings.heap_drop_box_id.as_deref(), Some("BOX"));
        assert_eq!(heap.settings.heap_box_depth, Some(-18.5));
        assert_eq!(heap.settings.heap_last_feed_depth, Some(2.25));
        assert_eq!(heap.settings.heap_required_vacuum_difference, Some(80));
        assert_eq!(heap.settings.heap_throw_away_failed_feeds, Some(4));
        assert_eq!(heap.settings.heap_poke_for_parts, Some(true));
        assert_eq!(heap.settings.way1_location.unwrap().x, 4.0);
        assert_eq!(heap.settings.way3_location.unwrap().y, 9.0);
        assert_eq!(update_feeder_xml(&source, &heap).unwrap(), source);
        heap.settings.heap_drop_box_id = Some("BOX2".to_owned());
        heap.settings.heap_box_depth = Some(-20.0);
        heap.settings.heap_required_vacuum_difference = Some(100);
        heap.settings.heap_poke_for_parts = Some(false);
        heap.settings.way2_location = Some(FeederLocation {
            units: LengthUnit::Millimeters,
            x: 7.0,
            y: 8.0,
            z: 0.0,
            rotation: 0.0,
        });
        let updated = update_feeder_xml(&source, &heap).unwrap();
        assert!(updated.contains(r#"dropBoxId="BOX2""#));
        assert!(updated.contains(r#"boxDepth="-20""#));
        assert!(updated.contains("<pokeForParts>false</pokeForParts>"));
        assert_eq!(FeederValues::from_xml(&updated, "HEAP").unwrap(), heap);
        assert_eq!(update_feeder_xml(&updated, &heap).unwrap(), updated);
        assert_machine_feeders_parse(&updated);
    }

    #[test]
    fn added_feeder_defaults_for_all_classes_are_parseable_and_round_trip() {
        let mut source = feeder_machine("");
        let classes = [
            "ReferenceAutoFeeder",
            "ReferenceTubeFeeder",
            "ReferenceStripFeeder",
            "ReferencePushPullFeeder",
            "BlindsFeeder",
            "ReferenceTrayFeeder",
            "ReferenceRotatedTrayFeeder",
            "ReferenceLoosePartFeeder",
            "AdvancedLoosePartFeeder",
            "ReferenceHeapFeeder",
            "RapidFeeder",
            "ReferenceDragFeeder",
            "ReferenceLeverFeeder",
            "PhotonFeeder",
        ];
        for (index, class) in classes.iter().enumerate() {
            let id = format!("NEW-{index}");
            let values = FeederValues::default_for_class(&id, class);
            values.validate().unwrap();
            source = add_feeder_xml(&source, &values).unwrap();
        }
        assert_machine_feeders_parse(&source);
        let saved = feeder_values_xml(&source).unwrap();
        assert_eq!(saved.len(), classes.len());
        for values in &saved {
            assert_eq!(update_feeder_xml(&source, values).unwrap(), source);
        }
        assert!(source.contains(r#"id="NEW-3""#));
        assert!(source.contains("<hole-1-location"));
        assert!(source.contains("<feed-mid-3-location"));
        assert!(source.contains("<feed-start-location"));
    }

    #[test]
    fn add_creates_missing_feeders_wrapper_and_preserves_other_xml() {
        let source = r#"<openpnp-machine>
   <machine class="org.openpnp.machine.reference.ReferenceMachine">
      <!-- keep comment -->
      <cameras/>
   </machine>
</openpnp-machine>"#;
        let mut values = FeederValues::default_for_class("F1", "ReferenceAutoFeeder");
        values.part_id = Some("P1".to_owned());
        values.settings.actuator_name = Some("Advance".to_owned());
        let updated = add_feeder_xml(source, &values).unwrap();
        assert!(updated.contains("<!-- keep comment -->"));
        assert!(updated.contains("<feeders>"));
        assert!(updated.contains(r#"id="F1""#));
        let listed = feeder_values_xml(&updated).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0], values);
        let removed = remove_feeder_xml(&updated, "F1").unwrap();
        assert!(!removed.contains("id=\"F1\""));
        assert!(removed.contains("<!-- keep comment -->"));
        assert!(removed.contains("<cameras/>"));
    }
}
