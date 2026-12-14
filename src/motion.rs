//! Nominal conversion between nozzle locations and configured controller axes.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

use crate::{
    geometry::Pose,
    xml::{self, Element},
};

const CHANNELS: [&str; 4] = ["X", "Y", "Z", "Rotation"];
const MOUNT_AXES: [&str; 4] = ["axis-X-id", "axis-Y-id", "axis-Z-id", "axis-rotation-id"];
const INPUT_AXES: [&str; 4] = [
    "input-axis-X-id",
    "input-axis-Y-id",
    "input-axis-Z-id",
    "input-axis-rotation-id",
];
const FACTORS: [&str; 4] = ["factor-x", "factor-y", "factor-z", "factor-rotation"];

#[derive(Debug)]
pub struct Kinematics {
    axes: HashMap<String, Axis>,
    nozzles: HashMap<String, NozzleMount>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AxisCoordinate {
    pub id: String,
    pub name: String,
    /// Optional controller binding. A virtual axis has neither a driver nor a letter.
    pub driver_id: Option<String>,
    pub letter: Option<String>,
    pub unit: AxisUnit,
    pub axis_type: AxisType,
    pub coordinate: f64,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AxisUnit {
    Millimeters,
    Degrees,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub enum AxisType {
    X,
    Y,
    Z,
    Rotation,
}

impl AxisType {
    pub(crate) fn variable(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Rotation => "Rotation",
        }
    }

    fn unit(self) -> AxisUnit {
        match self {
            Self::Rotation => AxisUnit::Degrees,
            _ => AxisUnit::Millimeters,
        }
    }
}

#[derive(Debug)]
struct Axis {
    kind: AxisKind,
    name: String,
    axis_type: AxisType,
}

#[derive(Debug)]
enum AxisKind {
    Controller {
        driver: String,
        letter: String,
        low: Option<f64>,
        high: Option<f64>,
        safe_low: Option<f64>,
        safe_high: Option<f64>,
    },
    Virtual {
        home: f64,
    },
    Linear {
        terms: Vec<(String, f64)>,
        offset: f64,
    },
    Unsupported(String),
}

#[derive(Debug)]
struct NozzleMount {
    axes: [Option<String>; 4],
    offsets: Pose,
    dynamic_safe_z: bool,
}

#[derive(Clone, Debug, Default)]
struct Expression {
    terms: BTreeMap<String, f64>,
    offset: f64,
}

impl Kinematics {
    pub fn load(machine_xml: impl AsRef<Path>) -> Result<Self> {
        xml::read(machine_xml.as_ref(), "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            let mut axes = HashMap::new();
            for node in xml::elements(machine, "axes") {
                let id = xml::required(node, "id")?;
                let axis = Axis::parse(node, id).with_context(|| format!("axis {id}"))?;
                ensure!(
                    axes.insert(id.to_owned(), axis).is_none(),
                    "duplicate axis {id}"
                );
            }
            let mut nozzles = HashMap::new();
            for head in xml::elements(machine, "heads") {
                for node in xml::elements(head, "nozzles") {
                    let id = xml::required(node, "id")?;
                    let nozzle = NozzleMount {
                        axes: MOUNT_AXES.map(|name| {
                            node.attribute(name)
                                .filter(|value| !value.is_empty())
                                .map(str::to_owned)
                        }),
                        offsets: xml::location(node, "head-offsets")?,
                        dynamic_safe_z: xml::bool_attr(node, "enable-dynamic-safe-z", false)?,
                    };
                    ensure!(
                        nozzles.insert(id.to_owned(), nozzle).is_none(),
                        "duplicate nozzle {id}"
                    );
                }
            }
            Ok(Self { axes, nozzles })
        })
    }

    /// Convert a nozzle pose using saved static head offsets and check configured
    /// controller soft limits. Coordinates are expressed in mm or degrees.
    pub fn raw_from_nozzle(&self, nozzle_id: &str, pose: Pose) -> Result<Vec<AxisCoordinate>> {
        let mount = self
            .nozzles
            .get(nozzle_id)
            .with_context(|| format!("unknown nozzle {nozzle_id:?}"))?;
        let expressions = self.mount_expressions(nozzle_id, mount)?;
        let coordinates = pose_array(pose);
        let offsets = pose_array(mount.offsets);
        let mut equations = Vec::new();
        let mut ids = BTreeSet::new();
        for index in 0..4 {
            ensure!(
                coordinates[index].is_finite(),
                "non-finite requested {}",
                CHANNELS[index]
            );
            let target = coordinates[index] - offsets[index];
            if let Some(expression) = &expressions[index] {
                ids.extend(expression.terms.keys().map(String::as_str));
                equations.push((expression, target - expression.offset));
            } else {
                ensure!(
                    target == 0.0,
                    "nozzle {nozzle_id} has no {} axis mapping",
                    CHANNELS[index]
                );
            }
        }
        let ids = ids.into_iter().collect::<Vec<_>>();
        let solution = solve(&equations, &ids)?;
        ids.into_iter()
            .zip(solution)
            .map(|(id, coordinate)| self.axes[id].coordinate(id, coordinate))
            .collect()
    }

    pub fn nozzle_pose_from_raw(
        &self,
        nozzle_id: &str,
        coordinates: &[AxisCoordinate],
    ) -> Result<Pose> {
        let mount = self
            .nozzles
            .get(nozzle_id)
            .with_context(|| format!("unknown nozzle {nozzle_id:?}"))?;
        let expressions = self.mount_expressions(nozzle_id, mount)?;
        let mut values = HashMap::new();
        for coordinate in coordinates {
            ensure!(
                coordinate.coordinate.is_finite(),
                "non-finite controller coordinate"
            );
            ensure!(
                values
                    .insert(coordinate.id.as_str(), coordinate.coordinate)
                    .is_none(),
                "duplicate coordinate for {}",
                coordinate.id
            );
        }
        let mut pose = pose_array(mount.offsets);
        for (index, expression) in expressions.iter().enumerate() {
            if let Some(expression) = expression {
                pose[index] += expression.offset;
                for (id, factor) in &expression.terms {
                    pose[index] += factor
                        * values
                            .get(id.as_str())
                            .with_context(|| format!("missing coordinate for {id}"))?;
                }
                ensure!(pose[index].is_finite(), "non-finite nozzle coordinate");
            }
        }
        Ok(Pose {
            x_mm: pose[0],
            y_mm: pose[1],
            z_mm: pose[2],
            rotation_deg: pose[3],
        })
    }

    /// Return the nozzle's configured traverse height, accounting for a carried
    /// part when dynamic Safe Z is enabled.
    pub fn traverse_z(&self, nozzle_id: &str, carried_height_mm: f64) -> Result<f64> {
        ensure!(
            carried_height_mm.is_finite() && carried_height_mm >= 0.0,
            "invalid carried part height"
        );
        let mount = self
            .nozzles
            .get(nozzle_id)
            .with_context(|| format!("unknown nozzle {nozzle_id:?}"))?;
        let axis = mount.axes[2]
            .as_ref()
            .context("nozzle has no configured Z mapping")?;
        let expression = self.expand(axis, &mut HashMap::new(), &mut HashSet::new())?;
        ensure!(
            expression.terms.len() == 1,
            "Safe Z requires an independent Z axis"
        );
        let (raw_id, factor) = expression.terms.first_key_value().unwrap();
        let to_nozzle_z = |coordinate| factor * coordinate + expression.offset + mount.offsets.z_mm;
        let (low, high) = match &self.axes[raw_id].kind {
            AxisKind::Controller {
                safe_low,
                safe_high,
                ..
            } => {
                let low = safe_low
                    .map(to_nozzle_z)
                    .context("Z axis has no configured lower Safe Z")?;
                let high = safe_high.map(to_nozzle_z);
                if let Some(high) = high {
                    (low.min(high), Some(low.max(high)))
                } else {
                    ensure!(*factor > 0.0, "reversed Z axis requires both Safe Z bounds");
                    (low, None)
                }
            }
            AxisKind::Virtual { home } => {
                let coordinate = to_nozzle_z(*home);
                (coordinate, Some(coordinate))
            }
            _ => bail!("unsupported Z axis for Safe Z"),
        };
        let target = low
            + if mount.dynamic_safe_z {
                carried_height_mm
            } else {
                0.0
            };
        ensure!(
            target.is_finite() && high.is_none_or(|bound| target <= bound),
            "dynamic Safe Z for {nozzle_id} exceeds its configured zone"
        );
        Ok(target)
    }

    fn mount_expressions(
        &self,
        nozzle_id: &str,
        mount: &NozzleMount,
    ) -> Result<[Option<Expression>; 4]> {
        ensure!(
            mount.axes.iter().any(Option::is_some),
            "nozzle {nozzle_id} has no configured axis mappings"
        );
        let mut expressions = [None, None, None, None];
        let mut cache = HashMap::new();
        for (expression, id) in expressions.iter_mut().zip(&mount.axes) {
            if let Some(id) = id {
                *expression = Some(self.expand(id, &mut cache, &mut HashSet::new())?);
            }
        }
        Ok(expressions)
    }

    fn expand<'a>(
        &'a self,
        id: &'a str,
        cache: &mut HashMap<&'a str, Expression>,
        stack: &mut HashSet<&'a str>,
    ) -> Result<Expression> {
        if let Some(expression) = cache.get(id) {
            return Ok(expression.clone());
        }
        ensure!(stack.insert(id), "cyclic axis mapping at {id}");
        ensure!(
            stack.len() <= 128,
            "axis mapping exceeds 128 levels at {id}"
        );
        let axis = self
            .axes
            .get(id)
            .with_context(|| format!("unknown mapped axis {id:?}"))?;
        let expression = match &axis.kind {
            AxisKind::Controller { .. } | AxisKind::Virtual { .. } => Expression {
                terms: BTreeMap::from([(id.to_owned(), 1.0)]),
                offset: 0.0,
            },
            AxisKind::Linear { terms, offset } => {
                let mut expression = Expression {
                    terms: BTreeMap::new(),
                    offset: *offset,
                };
                for (input, factor) in terms {
                    let input = self.expand(input, cache, stack)?;
                    expression.offset += factor * input.offset;
                    for (id, amount) in input.terms {
                        *expression.terms.entry(id).or_insert(0.0) += factor * amount;
                    }
                }
                expression.terms.retain(|_, factor| *factor != 0.0);
                ensure!(
                    expression.offset.is_finite()
                        && expression.terms.values().all(|n| n.is_finite()),
                    "non-finite axis transform at {id}"
                );
                expression
            }
            AxisKind::Unsupported(name) => bail!("axis {id} uses unsupported mapping {name}"),
        };
        stack.remove(id);
        cache.insert(id, expression.clone());
        Ok(expression)
    }
}

impl Axis {
    fn parse(node: Element<'_, '_>, id: &str) -> Result<Self> {
        let class = xml::required(node, "class")?
            .rsplit('.')
            .next()
            .unwrap_or_default();
        let axis_type = match xml::required(node, "type")? {
            "X" => AxisType::X,
            "Y" => AxisType::Y,
            "Z" => AxisType::Z,
            "Rotation" => AxisType::Rotation,
            kind => bail!("unknown axis type {kind:?}"),
        };
        let kind = match class {
            "ReferenceControllerAxis" => {
                let low = enabled_distance(node, "soft-limit-low-enabled", "soft-limit-low")?;
                let high = enabled_distance(node, "soft-limit-high-enabled", "soft-limit-high")?;
                ensure!(
                    !low.zip(high).is_some_and(|(lo, hi)| lo > hi),
                    "reversed soft limits"
                );
                AxisKind::Controller {
                    driver: xml::required(node, "driver-id")?.into(),
                    letter: xml::required(node, "letter")?.into(),
                    low,
                    high,
                    safe_low: enabled_distance(node, "safe-zone-low-enabled", "safe-zone-low")?,
                    safe_high: enabled_distance(node, "safe-zone-high-enabled", "safe-zone-high")?,
                }
            }
            "ReferenceVirtualAxis" => AxisKind::Virtual {
                home: xml::length_mm(node, "home-coordinate")?,
            },
            "ReferenceMappedAxis" => {
                let input_0 = xml::length_mm_or(node, "map-input-0", 0.0)?;
                let input_1 = xml::length_mm_or(node, "map-input-1", 1.0)?;
                let output_0 = xml::length_mm_or(node, "map-output-0", 0.0)?;
                let output_1 = xml::length_mm_or(node, "map-output-1", 1.0)?;
                let scale = (output_1 - output_0) / (input_1 - input_0);
                ensure!(scale.is_finite() && scale != 0.0, "degenerate mapped axis");
                AxisKind::Linear {
                    terms: vec![(xml::required(node, "input-axis-id")?.into(), scale)],
                    offset: output_0 - input_0 * scale,
                }
            }
            "ReferenceLinearTransformAxis" => {
                let mut terms = Vec::new();
                for (name, factor) in INPUT_AXES.into_iter().zip(FACTORS) {
                    let amount = node
                        .attribute(factor)
                        .unwrap_or("0")
                        .parse::<f64>()
                        .with_context(|| format!("invalid {factor}"))?;
                    ensure!(amount.is_finite(), "non-finite {factor}");
                    if amount != 0.0 {
                        terms.push((xml::required(node, name)?.into(), amount));
                    }
                }
                AxisKind::Linear {
                    terms,
                    offset: xml::length_mm(node, "offset")?,
                }
            }
            class => AxisKind::Unsupported(class.to_owned()),
        };
        Ok(Self {
            kind,
            name: node.attribute("name").unwrap_or(id).to_owned(),
            axis_type,
        })
    }

    fn coordinate(&self, id: &str, coordinate: f64) -> Result<AxisCoordinate> {
        ensure!(
            coordinate.is_finite(),
            "non-finite coordinate for axis {id}"
        );
        let (driver_id, letter) = match &self.kind {
            AxisKind::Controller {
                driver,
                letter,
                low,
                high,
                ..
            } => {
                ensure!(
                    low.is_none_or(|bound| coordinate >= bound)
                        && high.is_none_or(|bound| coordinate <= bound),
                    "axis {} target {coordinate} exceeds soft limits ({low:?}, {high:?})",
                    self.name
                );
                (Some(driver.clone()), Some(letter.clone()))
            }
            _ => (None, None),
        };
        Ok(AxisCoordinate {
            id: id.into(),
            name: self.name.clone(),
            driver_id,
            letter,
            unit: self.axis_type.unit(),
            axis_type: self.axis_type,
            coordinate,
        })
    }
}

/// Solve the configured mappings with row-scaled partial pivoting.
fn solve(equations: &[(&Expression, f64)], ids: &[&str]) -> Result<Vec<f64>> {
    ensure!(
        ids.len() <= equations.len(),
        "axis mapping has more controller coordinates than constraints"
    );
    let n = ids.len();
    let mut rows = equations
        .iter()
        .map(|(expression, target)| {
            let scale = expression
                .terms
                .values()
                .map(|f| f.abs())
                .fold(0.0_f64, f64::max)
                .max(f64::MIN_POSITIVE);
            let mut row = ids
                .iter()
                .map(|id| expression.terms.get(*id).copied().unwrap_or(0.0) / scale)
                .collect::<Vec<_>>();
            row.push(target / scale);
            ensure!(
                row.iter().all(|value| value.is_finite()),
                "non-finite axis constraint"
            );
            Ok(row)
        })
        .collect::<Result<Vec<_>>>()?;
    for column in 0..n {
        let pivot = (column..rows.len())
            .max_by(|a, b| rows[*a][column].abs().total_cmp(&rows[*b][column].abs()))
            .unwrap();
        ensure!(
            rows[pivot][column].abs() > 1e-12,
            "axis mapping is singular for {}",
            ids[column]
        );
        rows.swap(column, pivot);
        let value = rows[column][column];
        for entry in &mut rows[column][column..] {
            *entry /= value;
        }
        for row in 0..rows.len() {
            if row == column {
                continue;
            }
            let factor = rows[row][column];
            for index in column..=n {
                rows[row][index] -= factor * rows[column][index];
            }
        }
    }
    ensure!(
        rows[n..].iter().all(|row| row[n].abs() <= 1e-9),
        "axis mapping has conflicting coordinate constraints"
    );
    Ok(rows[..n].iter().map(|row| row[n]).collect())
}

fn enabled_distance(node: Element<'_, '_>, attribute: &str, child: &str) -> Result<Option<f64>> {
    xml::bool_attr(node, attribute, false)?
        .then(|| xml::length_mm(node, child))
        .transpose()
}

fn pose_array(pose: Pose) -> [f64; 4] {
    [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
}
