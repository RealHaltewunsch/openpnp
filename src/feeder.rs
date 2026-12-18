//! Saved feeder geometry and in-memory pocket tracking for simulation.

use anyhow::{Context, Result, bail, ensure};

use crate::{
    geometry::Pose,
    xml::{self, Element},
};

#[cfg(feature = "controller")]
pub(crate) const AUTO_FEEDER: &str = "org.openpnp.machine.reference.feeder.ReferenceAutoFeeder";
pub(crate) const SLOT_AUTO_FEEDER: &str =
    "org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder";
pub(crate) const SLOT_SCHULTZ_FEEDER: &str =
    "org.openpnp.machine.reference.feeder.SlotSchultzFeeder";

pub(crate) fn slot_assignment<'a, 'input>(
    machine: Element<'a, 'input>,
    slot: Element<'a, 'input>,
) -> Result<Option<Element<'a, 'input>>> {
    let property = match slot.attribute("class") {
        Some(SLOT_AUTO_FEEDER) => "ReferenceAutoFeederSlot.banks",
        Some(SLOT_SCHULTZ_FEEDER) => "SchultzFeederSlot.banks",
        _ => bail!("expected a slot feeder"),
    };
    let Some(feeder_id) = slot.attribute("feeder-id").filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    let bank_id = xml::required(slot, "bank-id")?;
    let unique = |mut matches: Vec<Element<'a, 'input>>, what: &str| -> Result<_> {
        ensure!(
            matches.len() == 1,
            "expected one {what}, found {}",
            matches.len()
        );
        Ok(matches.pop().unwrap())
    };
    let entry = unique(
        xml::elements(machine, "properties")
            .filter(|entry| {
                xml::child(*entry, "string").and_then(|key| key.text()) == Some(property)
            })
            .collect(),
        property,
    )?;
    let object = xml::child(entry, "object").context("missing feeder bank data")?;
    let bank = unique(
        xml::elements(object, "banks")
            .filter(|bank| bank.attribute("id") == Some(bank_id))
            .collect(),
        bank_id,
    )?;
    let feeder = unique(
        xml::elements(bank, "feeders")
            .filter(|feeder| feeder.attribute("id") == Some(feeder_id))
            .collect(),
        feeder_id,
    )?;
    ensure!(
        !xml::elements(machine, "feeders").any(|other| other != slot
            && other.attribute("class") == slot.attribute("class")
            && other.attribute("bank-id") == Some(bank_id)
            && other.attribute("feeder-id") == Some(feeder_id)),
        "feeder {feeder_id} in bank {bank_id} is assigned to multiple slots"
    );
    Ok(Some(feeder))
}

pub(crate) fn slot_pick_pose(slot: Element<'_, '_>, feeder: Element<'_, '_>) -> Result<Pose> {
    let location = xml::child(slot, "location").context("slot needs a saved location")?;
    for axis in ["x", "y", "z"] {
        xml::required(location, axis)?;
    }
    let base = xml::location(slot, "location")?;
    xml::child(feeder, "offsets").context("assigned feeder needs saved offsets")?;
    let offset = xml::location(feeder, "offsets")?;
    let (sin, cos) = base.rotation_deg.to_radians().sin_cos();
    let pose = Pose {
        x_mm: base.x_mm + offset.x_mm * cos - offset.y_mm * sin,
        y_mm: base.y_mm + offset.x_mm * sin + offset.y_mm * cos,
        z_mm: base.z_mm + offset.z_mm,
        rotation_deg: base.rotation_deg + offset.rotation_deg,
    };
    ensure!(
        [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
            .into_iter()
            .all(f64::is_finite),
        "non-finite slot feeder pick pose"
    );
    Ok(pose)
}

#[derive(Debug)]
pub(crate) struct Feeder {
    pub id: String,
    initial: Cursor,
    geometry: Geometry,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Cursor {
    count: u64,
    mode: FeedMode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FeedMode {
    Normal,
    SkipNext,
    Disabled,
}

#[derive(Debug)]
enum Geometry {
    Fixed(Option<Pose>),
    Tray(Tray),
    Strip(Strip),
    Unmodeled,
}

#[derive(Debug)]
struct Tray {
    origin: Pose,
    offsets_mm: [f64; 2],
    tray_rotation_deg: f64,
    columns: u64,
    rows: u64,
    column_major: bool,
    rotated: bool,
    capacity: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Strip {
    pub(crate) reference: Pose,
    pub(crate) last: Pose,
    pub(crate) part_pitch: f64,
    width: f64,
    rotation: f64,
    eia: bool,
    capacity: Option<u64>,
    #[cfg(feature = "controller")]
    vision_enabled: bool,
    #[cfg(feature = "controller")]
    has_saved_hole_coordinates: bool,
}

#[derive(Default)]
pub(crate) struct FeedSlot {
    pub pocket: Option<u64>,
    pub pick_pose: Option<Pose>,
}

impl Feeder {
    pub fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let class = node
            .attribute("class")
            .and_then(|name| name.rsplit('.').next());
        let mut initial = Cursor {
            count: 0,
            mode: match node.attribute("feed-options").unwrap_or("Normal") {
                "Normal" => FeedMode::Normal,
                "SkipNext" => FeedMode::SkipNext,
                "Disable" => FeedMode::Disabled,
                option => bail!("unknown feed option {option:?}"),
            },
        };
        let geometry = match class {
            Some("ReferenceAutoFeeder" | "ReferenceTubeFeeder" | "SchultzFeeder") => {
                Geometry::Fixed(
                    xml::child(node, "location")
                        .map(|_| xml::location(node, "location"))
                        .transpose()?,
                )
            }
            Some("ReferenceTrayFeeder" | "ReferenceRotatedTrayFeeder") => {
                let rotated = class == Some("ReferenceRotatedTrayFeeder");
                initial.count = count(node, "feed-count", 0)?;
                if rotated {
                    initial.mode = FeedMode::Normal; // The rotated tray always advances.
                }
                Geometry::Tray(Tray::parse(node, rotated, &mut initial.count)?)
            }
            Some("ReferenceStripFeeder") => {
                initial.count = count(node, "feed-count", 0)?;
                Geometry::Strip(Strip::parse(node)?)
            }
            _ => Geometry::Unmodeled,
        };
        Ok(Self {
            id: id.into(),
            initial,
            geometry,
        })
    }

    pub fn parse_slot(slot: Element<'_, '_>, id: &str, feeder: Element<'_, '_>) -> Result<Self> {
        let mut definition = Self::parse(slot, id)?;
        definition.geometry = Geometry::Fixed(Some(slot_pick_pose(slot, feeder)?));
        Ok(definition)
    }

    pub fn cursor(&self) -> Cursor {
        self.initial
    }

    #[cfg(feature = "controller")]
    pub fn requires_live_vision(&self) -> bool {
        matches!(&self.geometry, Geometry::Strip(strip) if strip.vision_enabled)
    }

    /// Saved starting pocket and cursor limit for feeders that advance pockets in live jobs.
    #[cfg(feature = "controller")]
    pub fn live_pockets(&self) -> Result<Option<(u64, u64)>> {
        self.live_pockets_with_vision(false)
    }

    #[cfg(feature = "controller")]
    pub fn live_pockets_with_vision(&self, allow: bool) -> Result<Option<(u64, u64)>> {
        let capacity = match &self.geometry {
            Geometry::Tray(tray) => tray.capacity,
            Geometry::Strip(strip) => {
                ensure!(
                    allow || !strip.vision_enabled,
                    "strip feeder {} requires camera alignment; live jobs require vision-enabled=false for a static strip",
                    self.id
                );
                ensure!(
                    strip.has_saved_hole_coordinates,
                    "strip feeder {} requires saved reference hole X/Y/Z and last hole X/Y",
                    self.id
                );
                // Java uses a signed int cursor. A zero max-feed-count leaves the
                // physical strip length to the operator.
                let java_limit = i32::MAX as u64;
                let capacity = strip.capacity.unwrap_or(java_limit);
                ensure!(
                    self.initial.count <= java_limit && capacity <= java_limit,
                    "strip feeder {} feed-count or max-feed-count exceeds the OpenPnP cursor range",
                    self.id
                );
                capacity
            }
            _ => return Ok(None),
        };
        Ok(Some((self.initial.count, capacity)))
    }

    pub fn feed(&self, cursor: &mut Cursor) -> Result<Option<FeedSlot>> {
        let (pocket, pick_pose) = match &self.geometry {
            Geometry::Unmodeled => return Ok(Some(FeedSlot::default())),
            Geometry::Fixed(pose) => {
                return Ok(Some(FeedSlot {
                    pocket: None,
                    pick_pose: *pose,
                }));
            }
            Geometry::Tray(tray) => {
                if cursor.count >= tray.capacity {
                    return Ok(None);
                }
                let pocket = cursor.next_pocket()?;
                (pocket, tray.pose(pocket))
            }
            Geometry::Strip(strip) => {
                let pocket = cursor.next_pocket()?;
                if strip.capacity.is_some_and(|capacity| pocket > capacity) {
                    return Ok(None);
                }
                (pocket, strip.pose(pocket))
            }
        };
        ensure!(
            [
                pick_pose.x_mm,
                pick_pose.y_mm,
                pick_pose.z_mm,
                pick_pose.rotation_deg
            ]
            .iter()
            .all(|coordinate| coordinate.is_finite()),
            "non-finite pocket coordinates for {}",
            self.id
        );
        cursor.count = pocket;
        if cursor.mode == FeedMode::SkipNext {
            cursor.mode = FeedMode::Normal;
        }
        Ok(Some(FeedSlot {
            pocket: Some(pocket),
            pick_pose: Some(pick_pose),
        }))
    }
}

impl Cursor {
    fn next_pocket(self) -> Result<u64> {
        if self.count == 0 || self.mode == FeedMode::Normal {
            self.count.checked_add(1).context("feed count overflow")
        } else {
            Ok(self.count)
        }
    }
}

impl Tray {
    fn parse(node: Element<'_, '_>, rotated: bool, feed_count: &mut u64) -> Result<Self> {
        let (col_attribute, row_attribute) = if rotated {
            ("tray-count-cols", "tray-count-rows")
        } else {
            ("tray-count-x", "tray-count-y")
        };
        let columns = size(node, col_attribute)?;
        let rows = size(node, row_attribute)?;
        let capacity = columns
            .checked_mul(rows)
            .context("tray capacity overflow")?;
        let mut origin = xml::location(node, "location")?;
        let offsets = xml::location(node, "offsets")?;
        let mut column_major = !rotated && columns >= rows;
        let mut component_rotation = 0.0;
        if rotated {
            let mut legacy_order = xml::bool_attr(node, "legacy-picking-in-progress", false)?;
            component_rotation = xml::number_attr(node, "component-rotation-in-tray", 0.0)?;
            if node.attribute("tray-rotation").is_some() {
                let legacy_rotation = xml::number_attr(node, "tray-rotation", 0.0)?;
                component_rotation = origin.rotation_deg - legacy_rotation;
                origin.rotation_deg = legacy_rotation;
                if (1..capacity).contains(feed_count) {
                    *feed_count += 1;
                    legacy_order = true;
                }
            }
            column_major = legacy_order && columns >= rows;
        }
        let tray_rotation_deg = origin.rotation_deg;
        origin.rotation_deg += component_rotation;
        Ok(Self {
            origin,
            offsets_mm: [offsets.x_mm, offsets.y_mm],
            tray_rotation_deg,
            columns,
            rows,
            capacity,
            column_major,
            rotated,
        })
    }

    fn pose(&self, pocket: u64) -> Pose {
        let index = pocket - 1;
        let (col, row) = if self.column_major {
            (index / self.rows, index % self.rows)
        } else {
            (index % self.columns, index / self.columns)
        };
        let x = self.offsets_mm[0] * col as f64;
        let y = self.offsets_mm[1] * row as f64;
        let [dx, dy] = if self.rotated {
            rotate(x, -y, self.tray_rotation_deg)
        } else {
            [x, y]
        };
        Pose {
            x_mm: self.origin.x_mm + dx,
            y_mm: self.origin.y_mm + dy,
            ..self.origin
        }
    }
}

impl Strip {
    pub(crate) fn parse(node: Element<'_, '_>) -> Result<Self> {
        let reference = xml::location(node, "reference-hole-location")?;
        let last = xml::location(node, "last-hole-location")?;
        let dx = last.x_mm - reference.x_mm;
        let dy = last.y_mm - reference.y_mm;
        let distance = dx.hypot(dy);
        let width = xml::length_mm_or(node, "tape-width", 8.0)?;
        let part_pitch = xml::length_mm_or(node, "part-pitch", 4.0)?;
        ensure!(
            width > 1.0 && part_pitch > 0.0,
            "strip tape width or part pitch is invalid"
        );
        ensure!(
            distance.is_finite() && distance > 0.0,
            "strip feeder requires two distinct sprocket hole positions"
        );
        let eia = node
            .attribute("standard-eia-481")
            .map(xml::boolean)
            .transpose()?;
        let alternate_eia = node
            .attribute("standard-eia481")
            .map(xml::boolean)
            .transpose()?;
        ensure!(
            eia.zip(alternate_eia)
                .is_none_or(|(saved, alternate)| saved == alternate),
            "strip feeder has conflicting standard-eia-481 and standard-eia481 values"
        );
        let eia = eia.or(alternate_eia);
        let mut rotation = xml::location(node, "location")?.rotation_deg;
        if eia.is_none() {
            rotation = (rotation + 90.0).rem_euclid(360.0) - 180.0;
        }
        let eia = eia.unwrap_or(true);
        let maximum = count(node, "max-feed-count", 0)?;
        #[cfg(feature = "controller")]
        let has_hole_coordinates = |name, axes: &[&str]| {
            xml::child(node, name)
                .is_some_and(|hole| axes.iter().all(|axis| hole.attribute(*axis).is_some()))
        };
        Ok(Self {
            reference,
            last,
            part_pitch,
            width,
            rotation,
            eia,
            capacity: (maximum > 0).then_some(maximum),
            #[cfg(feature = "controller")]
            vision_enabled: xml::bool_attr(node, "vision-enabled", true)?,
            #[cfg(feature = "controller")]
            has_saved_hole_coordinates: has_hole_coordinates(
                "reference-hole-location",
                &["x", "y", "z"],
            ) && has_hole_coordinates(
                "last-hole-location",
                &["x", "y"],
            ),
        })
    }

    #[cfg(feature = "controller")]
    pub(crate) fn with_holes(&self, reference: Pose, last: Pose) -> Result<Self> {
        let span = (last.x_mm - reference.x_mm).hypot(last.y_mm - reference.y_mm);
        ensure!(
            span.is_finite() && span > 0.0,
            "strip vision produced coincident or invalid sprocket references"
        );
        Ok(Self {
            reference,
            last,
            ..self.clone()
        })
    }

    pub(crate) fn pose(&self, pocket: u64) -> Pose {
        let dx = self.last.x_mm - self.reference.x_mm;
        let dy = self.last.y_mm - self.reference.y_mm;
        let span = dx.hypot(dy);
        let holes = (span / 4.0).round();
        let pitch = if holes > 0.0 {
            self.part_pitch / 4.0 * span / holes
        } else {
            4.0
        };
        let orientation = (self.reference.y_mm - self.last.y_mm)
            .atan2(self.reference.x_mm - self.last.x_mm)
            .to_degrees()
            - 90.0;
        // The reference hole viewed from the last hole defines the lateral direction.
        let offset = rotate(self.width / 2.0 - 0.5, 2.0, orientation);
        let distance = (pocket - 1) as f64 * pitch;
        Pose {
            x_mm: self.reference.x_mm + offset[0] + distance * (dx / span),
            y_mm: self.reference.y_mm + offset[1] + distance * (dy / span),
            z_mm: self.reference.z_mm,
            rotation_deg: orientation + if self.eia { 90.0 } else { 0.0 } + self.rotation,
        }
    }
}

fn rotate(x: f64, y: f64, angle_deg: f64) -> [f64; 2] {
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}

fn count(node: Element<'_, '_>, name: &str, default: u64) -> Result<u64> {
    node.attribute(name)
        .map(str::parse::<u64>)
        .transpose()
        .with_context(|| format!("invalid {name}"))
        .map(|value| value.unwrap_or(default))
}

fn size(node: Element<'_, '_>, name: &str) -> Result<u64> {
    let value = node
        .attribute(name)
        .unwrap_or("1")
        .parse::<i32>()
        .with_context(|| format!("invalid {name}"))?;
    Ok(value.max(1) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use roxmltree::Document;

    fn parse(source: &str) -> Feeder {
        let doc = Document::parse(source).unwrap();
        Feeder::parse(doc.root_element(), "test").unwrap()
    }

    #[test]
    fn resolves_slot_part_and_rotates_pick_offsets() {
        let doc = roxmltree::Document::parse(
            r#"<machine>
                <properties><entry>
                    <string>ReferenceAutoFeederSlot.banks</string>
                    <object><banks><bank id="B"><feeders><feeder id="F" part-id="P">
                        <offsets units="Millimeters" x="2" y="3" z="1" rotation="15"/>
                    </feeder></feeders></bank></banks></object>
                </entry></properties>
                <feeders><feeder class="org.openpnp.machine.reference.feeder.ReferenceSlotAutoFeeder"
                    id="S" bank-id="B" feeder-id="F" part-id="">
                    <location units="Millimeters" x="30" y="35" z="-4" rotation="90"/>
                </feeder></feeders>
            </machine>"#,
        )
        .unwrap();
        let machine = doc.root_element();
        let slot = xml::elements(machine, "feeders").next().unwrap();
        let assignment = slot_assignment(machine, slot).unwrap().unwrap();
        assert_eq!(assignment.attribute("part-id"), Some("P"));
        assert_eq!(
            slot_pick_pose(slot, assignment).unwrap(),
            Pose {
                x_mm: 27.0,
                y_mm: 37.0,
                z_mm: -3.0,
                rotation_deg: 105.0,
            }
        );
    }

    #[test]
    fn rotated_tray_advances_across_rows_and_stops_at_capacity() {
        let feeder = parse(
            r#"<feeder class="ReferenceRotatedTrayFeeder" tray-count-cols="2" tray-count-rows="2"
                       feed-count="1" component-rotation-in-tray="45">
                   <location units="Millimeters" x="30" y="40" z="-10" rotation="90"/>
                   <offsets units="Millimeters" x="5" y="10"/>
               </feeder>"#,
        );
        let mut cursor = feeder.cursor();
        for (pocket, x, y) in [(2, 30.0, 45.0), (3, 40.0, 40.0), (4, 40.0, 45.0)] {
            let slot = feeder.feed(&mut cursor).unwrap().unwrap();
            assert_eq!(slot.pocket, Some(pocket));
            let pose = slot.pick_pose.unwrap();
            assert!((pose.x_mm - x).abs() < 1e-8);
            assert!((pose.y_mm - y).abs() < 1e-8);
            assert_eq!(pose.rotation_deg, 135.0);
        }
        assert!(feeder.feed(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn strip_preserves_java_eia_flag_and_legacy_rotation() {
        let first_rotation = |attributes: &str| {
            let input = format!(
                r#"<feeder class="ReferenceStripFeeder" {attributes}>
                    <location units="Millimeters" rotation="25"/>
                    <reference-hole-location units="Millimeters" x="10" y="10" z="-5"/>
                    <last-hole-location units="Millimeters" x="18" y="10"/>
                </feeder>"#
            );
            let doc = Document::parse(&input).unwrap();
            let strip = Strip::parse(doc.root_element())?;
            Ok::<_, anyhow::Error>(strip.pose(1).rotation_deg)
        };
        for attributes in [
            r#"standard-eia-481="true""#,
            r#"standard-eia481="true""#,
            r#"standard-eia-481="true" standard-eia481="true""#,
        ] {
            assert_eq!(first_rotation(attributes).unwrap(), 205.0);
        }
        assert_eq!(
            first_rotation(r#"standard-eia-481="false""#).unwrap(),
            115.0
        );
        assert_eq!(first_rotation("").unwrap(), 115.0);
        let conflict =
            first_rotation(r#"standard-eia-481="true" standard-eia481="false""#).unwrap_err();
        assert!(
            conflict
                .to_string()
                .contains("conflicting standard-eia-481")
        );
    }

    #[test]
    fn strip_scales_part_pitch_from_the_sprocket_holes() {
        let feeder = parse(
            r#"<feeder class="ReferenceStripFeeder" standard-eia481="true" max-feed-count="2">
                   <reference-hole-location units="Millimeters" x="10" y="10" z="-5"/>
                   <last-hole-location units="Millimeters" x="18.2" y="10" z="-5"/>
                   <part-pitch units="Millimeters" value="2"/>
               </feeder>"#,
        );
        let mut cursor = feeder.cursor();
        let first = feeder
            .feed(&mut cursor)
            .unwrap()
            .unwrap()
            .pick_pose
            .unwrap();
        let second = feeder
            .feed(&mut cursor)
            .unwrap()
            .unwrap()
            .pick_pose
            .unwrap();
        assert_eq!(first.z_mm, -5.0);
        assert!((first.x_mm - 8.0).abs() < 1e-8);
        assert!((first.y_mm - 13.5).abs() < 1e-8);
        assert!((second.x_mm - first.x_mm - 2.05).abs() < 1e-8);
        assert!(feeder.feed(&mut cursor).unwrap().is_none());
    }
}
