//! Saved feeder geometry and in-memory pocket tracking for simulation.

use anyhow::{Context, Result, bail, ensure};

use crate::{
    geometry::Pose,
    xml::{self, Element},
};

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

#[derive(Debug)]
struct Strip {
    reference: Pose,
    along: [f64; 2],
    offset: [f64; 2],
    pitch: f64,
    angle: f64,
    capacity: Option<u64>,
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
            Some("ReferenceAutoFeeder" | "ReferenceTubeFeeder") => Geometry::Fixed(
                xml::child(node, "location")
                    .map(|_| xml::location(node, "location"))
                    .transpose()?,
            ),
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

    pub fn cursor(&self) -> Cursor {
        self.initial
    }

    /// Saved starting pocket and total capacity for feeders that advance pockets.
    #[cfg(feature = "controller")]
    pub fn pockets(&self) -> Option<(u64, u64)> {
        match &self.geometry {
            Geometry::Tray(tray) => Some((self.initial.count, tray.capacity)),
            Geometry::Strip(strip) => Some((self.initial.count, strip.capacity?)),
            _ => None,
        }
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
    fn parse(node: Element<'_, '_>) -> Result<Self> {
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
        let holes = (distance / 4.0).round();
        let pitch = if holes > 0.0 {
            part_pitch / 4.0 * distance / holes
        } else {
            4.0
        };
        // The reference hole viewed from the last hole defines the lateral direction.
        let orientation = (reference.y_mm - last.y_mm)
            .atan2(reference.x_mm - last.x_mm)
            .to_degrees()
            - 90.0;
        let offset = rotate(width / 2.0 - 0.5, 2.0, orientation);
        let mut rotation = xml::location(node, "location")?.rotation_deg;
        if node.attribute("standard-eia481").is_none() {
            rotation = (rotation + 90.0).rem_euclid(360.0) - 180.0;
        }
        let eia = xml::bool_attr(node, "standard-eia481", true)?;
        let maximum = count(node, "max-feed-count", 0)?;
        Ok(Self {
            reference,
            along: [dx / distance, dy / distance],
            offset,
            pitch,
            angle: orientation + if eia { 90.0 } else { 0.0 } + rotation,
            capacity: (maximum > 0).then_some(maximum),
        })
    }

    fn pose(&self, pocket: u64) -> Pose {
        let distance = (pocket - 1) as f64 * self.pitch;
        Pose {
            x_mm: self.reference.x_mm + self.offset[0] + distance * self.along[0],
            y_mm: self.reference.y_mm + self.offset[1] + distance * self.along[1],
            z_mm: self.reference.z_mm,
            rotation_deg: self.angle,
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
