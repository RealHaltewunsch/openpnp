//! Nominal conversion between nozzle locations and configured controller axes.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

use crate::{
    geometry::Pose,
    model::{
        AxisKind as ModelAxisKind, AxisType as ModelAxisType, Length, LengthUnit,
        NozzleRotationMode, ReferenceAxis, ReferenceNozzle,
    },
    xml,
};

const CHANNELS: [&str; 4] = ["X", "Y", "Z", "Rotation"];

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
        limit_rotation: bool,
        home: Option<f64>,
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
    CounterCam {
        input: String,
        cam: Cam,
    },
    ClockwiseCam {
        counter: String,
    },
    Unsupported(String),
}

#[derive(Debug)]
struct NozzleMount {
    axes: [Option<String>; 4],
    offsets: Pose,
    dynamic_safe_z: bool,
    rotation_mode: String,
    articulation_tolerance: [f64; 2],
}

#[derive(Clone, Debug, Default)]
struct Expression {
    terms: BTreeMap<String, f64>,
    offset: f64,
    stages: Vec<UnaryTransform>,
}

#[derive(Clone, Copy, Debug)]
enum UnaryTransform {
    Linear { scale: f64, offset: f64 },
    Cam { cam: Cam, direction: f64 },
}

#[derive(Clone, Copy, Debug)]
struct Cam {
    arms_angle_deg: f64,
    radius_mm: f64,
    wheel_offset_mm: f64,
}

impl Kinematics {
    #[cfg(feature = "controller")]
    pub(crate) fn checked_raw_coordinate(&self, id: &str, value: f64) -> Result<AxisCoordinate> {
        self.axes
            .get(id)
            .with_context(|| format!("unknown axis {id}"))?
            .coordinate(id, value)
    }

    pub fn load(machine_xml: impl AsRef<Path>) -> Result<Self> {
        xml::read(machine_xml.as_ref(), "openpnp-machine", |root| {
            let machine = xml::child(root, "machine").context("missing <machine> element")?;
            let mut axes = HashMap::new();
            for node in xml::elements(machine, "axes") {
                let label = node.attribute("id").unwrap_or("?");
                let model = ReferenceAxis::parse(node).with_context(|| format!("axis {label}"))?;
                let id = model.id.clone();
                let axis = Axis::from_model(&model).with_context(|| format!("axis {id}"))?;
                ensure!(
                    axes.insert(id.clone(), axis).is_none(),
                    "duplicate axis {id}"
                );
            }
            let mut nozzles = HashMap::new();
            for head in xml::elements(machine, "heads") {
                let head_id = head
                    .attribute("id")
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned);
                for node in xml::elements(head, "nozzles") {
                    let label = node.attribute("id").unwrap_or("?");
                    let model = ReferenceNozzle::parse_for_head(node, head_id.clone())
                        .with_context(|| format!("nozzle {label}"))?;
                    let id = model.id.clone();
                    let nozzle = NozzleMount {
                        axes: [
                            model.axis_x_id.clone(),
                            model.axis_y_id.clone(),
                            model.axis_z_id.clone(),
                            model.axis_rotation_id.clone(),
                        ],
                        offsets: model.head_offsets.to_pose()?,
                        dynamic_safe_z: model.enable_dynamic_safe_z,
                        rotation_mode: match model.rotation_mode {
                            NozzleRotationMode::AbsolutePartAngle => "AbsolutePartAngle",
                            NozzleRotationMode::PlacementAngle => "PlacementAngle",
                            NozzleRotationMode::MinimalRotation => "MinimalRotation",
                            NozzleRotationMode::LimitedArticulation => "LimitedArticulation",
                        }
                        .to_owned(),
                        articulation_tolerance: [
                            model.max_pick_articulation_angle,
                            model.max_alignment_articulation_angle,
                        ],
                    };
                    ensure!(
                        nozzles.insert(id.clone(), nozzle).is_none(),
                        "duplicate nozzle {id}"
                    );
                }
            }
            Ok(Self { axes, nozzles })
        })
    }

    pub(crate) fn uses_rotation_offset(&self, nozzle_id: &str) -> Result<bool> {
        let mount = self
            .nozzles
            .get(nozzle_id)
            .with_context(|| format!("unknown nozzle {nozzle_id:?}"))?;
        match mount.rotation_mode.as_str() {
            "AbsolutePartAngle" | "MinimalRotation" => Ok(false),
            "PlacementAngle" | "LimitedArticulation" => Ok(true),
            mode => bail!(
                "unsupported nozzle rotation mode {mode:?} for {nozzle_id} in offline motion preview"
            ),
        }
    }

    pub(crate) fn uses_minimal_rotation(&self, nozzle_id: &str) -> bool {
        self.nozzles
            .get(nozzle_id)
            .is_some_and(|mount| mount.rotation_mode == "MinimalRotation")
    }

    fn minimal_rotation_axis(&self, nozzle_id: &str) -> Result<(Expression, f64)> {
        let mount = &self.nozzles[nozzle_id];
        let mapped = mount.axes[3]
            .as_deref()
            .context("MinimalRotation needs a rotation axis")?;
        let expression = self.expand(mapped, &mut HashMap::new(), &mut HashSet::new())?;
        ensure!(
            expression.terms.len() == 1,
            "MinimalRotation needs an independent rotation axis"
        );
        let (id, _) = expression.terms.first_key_value().unwrap();
        let axis = &self.axes[id];
        ensure!(
            matches!(axis.axis_type, AxisType::Rotation),
            "MinimalRotation needs a raw rotation axis"
        );
        Ok((expression, mount.offsets.rotation_deg))
    }

    pub(crate) fn minimal_placeholder_rotation(&self, nozzle_id: &str) -> Result<f64> {
        let (expression, offset) = self.minimal_rotation_axis(nozzle_id)?;
        let (id, factor) = expression.terms.first_key_value().unwrap();
        let raw = match &self.axes[id].kind {
            AxisKind::Controller { low, high, .. } => {
                let mut raw = 0.0_f64;
                if let Some(low) = low {
                    raw = raw.max(*low);
                }
                if let Some(high) = high {
                    raw = raw.min(*high);
                }
                raw
            }
            AxisKind::Virtual { home } => *home,
            _ => bail!("MinimalRotation needs a raw rotation axis"),
        };
        let rotation = expression.apply_stages(raw * factor + expression.offset) + offset;
        ensure!(
            rotation.is_finite(),
            "invalid MinimalRotation placeholder for {nozzle_id}"
        );
        Ok(rotation)
    }

    pub(crate) fn minimal_pick_offset(
        &self,
        nozzle_id: &str,
        pick_deg: f64,
        raw_positions: &HashMap<String, f64>,
    ) -> Result<f64> {
        let (expression, offset) = self.minimal_rotation_axis(nozzle_id)?;
        let (id, factor) = expression.terms.first_key_value().unwrap();
        let axis = &self.axes[id];
        let raw = match raw_positions.get(id) {
            Some(raw) => *raw,
            None => {
                let home = match &axis.kind {
                    AxisKind::Controller { home, .. } => *home,
                    AxisKind::Virtual { home } => Some(*home),
                    _ => None,
                }
                .with_context(|| {
                    format!(
                        "MinimalRotation preview needs a configured home-coordinate for axis {id}"
                    )
                })?;
                axis.coordinate(id, home)?.coordinate
            }
        };
        let current = expression.apply_stages(raw * factor + expression.offset) + offset;
        let delta = pick_deg - current;
        ensure!(
            delta.is_finite(),
            "invalid MinimalRotation angle for {nozzle_id}"
        );
        // Equivalent to Java angleNorm modulo one turn, with the physical
        // winding carried from home or the prior move for absolute G-code.
        Ok(delta)
    }

    pub(crate) fn pair_rotation_offsets(
        &self,
        nozzle_id: &str,
        pick: f64,
        place: f64,
    ) -> Result<[f64; 2]> {
        let mount = &self.nozzles[nozzle_id];
        if mount.rotation_mode == "PlacementAngle" {
            return Ok([place; 2]);
        }

        let axis = mount.axes[3]
            .as_deref()
            .context("LimitedArticulation needs a rotation axis")?;
        let expression = self.expand(axis, &mut HashMap::new(), &mut HashSet::new())?;
        ensure!(
            expression.terms.len() == 1,
            "LimitedArticulation needs an independent rotation axis"
        );
        let (axis_id, factor) = expression.terms.first_key_value().unwrap();
        let axis = &self.axes[axis_id];
        let configured_limits = match &axis.kind {
            AxisKind::Controller {
                low,
                high,
                limit_rotation: true,
                ..
            } if matches!(axis.axis_type, AxisType::Rotation) => {
                let transform = |raw| {
                    expression.apply_stages(factor * raw + expression.offset)
                        + mount.offsets.rotation_deg
                };
                let low = transform(low.unwrap_or(-180.0));
                let high = transform(high.unwrap_or(180.0));
                Some((low.min(high), low.max(high)))
            }
            _ => None,
        };
        let (low, high) = configured_limits.unwrap_or((-180.0, 180.0));
        let span = high - low;
        let [pick_tolerance, alignment_tolerance] = mount.articulation_tolerance;
        let tolerance = pick_tolerance + alignment_tolerance;
        ensure!(
            span.is_finite()
                && span > 0.0
                && tolerance.is_finite()
                && pick_tolerance >= 0.0
                && alignment_tolerance >= 0.0,
            "invalid LimitedArticulation range or tolerance for {nozzle_id}"
        );
        let normalize = |angle: f64| {
            let angle = angle % 360.0;
            if angle > 180.0 {
                angle - 360.0
            } else if angle < -180.0 {
                angle + 360.0
            } else {
                angle
            }
        };
        let delta = normalize(place - pick);
        let maximum = delta
            + if delta == 0.0 {
                0.0
            } else {
                delta.signum() * tolerance
            };
        let start = if maximum.abs() < span {
            (low + high) / 2.0 - maximum / 2.0
        } else {
            let reserve = if tolerance == 0.0 {
                0.0
            } else {
                (span - delta.abs()) * pick_tolerance / tolerance
            };
            if delta > 0.0 {
                low + reserve
            } else {
                high - reserve
            }
        };
        let offset = normalize(pick - start);
        let fit = |nominal: f64| -> Result<f64> {
            let target = nominal - offset;
            if let Some((low, high)) = configured_limits {
                let wrapped = if (low..=high).contains(&target) {
                    target
                } else {
                    low + (target - low).rem_euclid(360.0)
                };
                ensure!(
                    wrapped <= high + 1e-8,
                    "LimitedArticulation nozzle {nozzle_id} cannot reach {target}° within {low}°..{high}°"
                );
                Ok(nominal - wrapped.min(high))
            } else {
                Ok(offset)
            }
        };
        Ok([fit(pick)?, fit(place)?])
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
                let affine = expression
                    .invert_stages(target)
                    .with_context(|| format!("mapping nozzle {nozzle_id} {}", CHANNELS[index]))?;
                equations.push((expression, affine - expression.offset));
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
                let mut affine = expression.offset;
                for (id, factor) in &expression.terms {
                    affine += factor
                        * values
                            .get(id.as_str())
                            .with_context(|| format!("missing coordinate for {id}"))?;
                }
                pose[index] += expression.apply_stages(affine);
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

    /// Validate coordinates reported by a single controller against this nozzle's
    /// raw axis mappings and reconstruct its pose with saved static offsets.
    /// The caller supplies the identity of the driver that produced the report.
    #[cfg(feature = "controller")]
    pub fn checked_nozzle_position(
        &self,
        nozzle_id: &str,
        driver_id: &str,
        report: &crate::controller::PositionReport,
    ) -> Result<(Vec<AxisCoordinate>, Pose)> {
        let mount = self
            .nozzles
            .get(nozzle_id)
            .with_context(|| format!("unknown nozzle {nozzle_id:?}"))?;
        let expressions = self.mount_expressions(nozzle_id, mount)?;
        let mapped: BTreeSet<_> = expressions
            .iter()
            .flatten()
            .flat_map(|expression| expression.terms.keys().map(String::as_str))
            .collect();
        ensure!(
            !mapped.is_empty(),
            "nozzle {nozzle_id} has no raw axis mappings"
        );
        let mut reported = HashMap::new();
        for axis in &report.axes {
            ensure!(
                reported.insert(axis.axis_id.as_str(), axis).is_none(),
                "duplicate reported coordinate for {}",
                axis.axis_id
            );
        }

        let mut letters = HashSet::new();
        let coordinates = mapped
            .into_iter()
            .map(|id| {
                let axis = &self.axes[id];
                let AxisKind::Controller { driver, letter, .. } = &axis.kind else {
                    bail!("mapped axis {id} is not backed by a controller");
                };
                ensure!(
                    driver == driver_id,
                    "mapped axis {id} belongs to driver {driver}, expected {driver_id}"
                );
                ensure!(
                    letters.insert(letter.as_str()),
                    "driver {driver} has duplicate mapped axis letter {letter}"
                );
                let measured = reported
                    .get(id)
                    .with_context(|| format!("controller report is missing mapped axis {id}"))?;
                ensure!(
                    &measured.letter == letter,
                    "reported axis {id} has letter {:?}, expected {letter:?}",
                    measured.letter
                );
                let unit = axis.axis_type.unit();
                ensure!(
                    measured.unit == unit,
                    "reported axis {id} has unit {:?}, expected {unit:?}",
                    measured.unit
                );
                axis.coordinate(id, measured.coordinate)
            })
            .collect::<Result<Vec<_>>>()?;
        let pose = self.nozzle_pose_from_raw(nozzle_id, &coordinates)?;
        Ok((coordinates, pose))
    }

    /// Validate a raw XY jog with every nozzle already at its configured Safe Z.
    #[cfg(feature = "controller")]
    pub(crate) fn checked_xy_at_safe_z(
        &self,
        driver_id: &str,
        report: &crate::controller::PositionReport,
        x_mm: f64,
        y_mm: f64,
    ) -> Result<(&str, Vec<AxisCoordinate>)> {
        let (first_id, first) = self
            .nozzles
            .iter()
            .min_by_key(|(id, _)| *id)
            .context("no configured nozzles")?;
        let direct_xy = |mount: &NozzleMount| -> Result<[String; 2]> {
            let mut ids = [String::new(), String::new()];
            for (index, letter) in ["X", "Y"].into_iter().enumerate() {
                let id = mount.axes[index]
                    .as_deref()
                    .with_context(|| format!("missing {letter} axis mapping"))?;
                let AxisKind::Controller {
                    driver,
                    letter: axis_letter,
                    low,
                    high,
                    ..
                } = &self.axes.get(id).context("unknown lateral axis")?.kind
                else {
                    bail!("setup jog requires a direct {letter} controller axis");
                };
                ensure!(
                    driver == driver_id && axis_letter == letter && low.is_some() && high.is_some(),
                    "setup jog requires a bounded {letter} axis on {driver_id}"
                );
                ids[index] = id.to_owned();
            }
            Ok(ids)
        };
        let xy = direct_xy(first)?;
        let get = |id: &str, axis: &Axis| -> Result<f64> {
            let mut matches = report.axes.iter().filter(|reported| reported.axis_id == id);
            let value = matches
                .next()
                .with_context(|| format!("controller omitted axis {id}"))?;
            let checked = axis.coordinate(id, value.coordinate)?;
            ensure!(
                matches.next().is_none()
                    && checked.letter.as_deref() == Some(&value.letter)
                    && checked.unit == value.unit,
                "invalid report for axis {id}"
            );
            Ok(value.coordinate)
        };
        for (id, mount) in &self.nozzles {
            ensure!(
                direct_xy(mount)? == xy,
                "nozzle {id} uses a different XY mapping"
            );
            let expressions = self.mount_expressions(id, mount)?;
            let z = expressions[2]
                .as_ref()
                .context("missing nozzle Z mapping")?;
            ensure!(z.terms.len() == 1, "nozzle {id} has a coupled Z mapping");
            let (z_id, _) = z
                .terms
                .first_key_value()
                .context("missing nozzle Z input")?;
            if let Some(rotation) = &expressions[3] {
                ensure!(
                    !rotation
                        .terms
                        .keys()
                        .any(|key| xy.contains(key) || key == z_id),
                    "nozzle {id} rotation is coupled to translation"
                );
            }
            let z_axis = &self.axes[z_id];
            let AxisKind::Controller {
                driver,
                safe_low: Some(low),
                safe_high: Some(high),
                ..
            } = &z_axis.kind
            else {
                bail!("nozzle {id} needs controller Safe Z lower and upper bounds");
            };
            ensure!(
                driver == driver_id && z_axis.axis_type.variable() == "Z" && !xy.contains(z_id),
                "nozzle {id} Z is not independent on {driver_id}"
            );
            let measured = get(z_id, z_axis)?;
            ensure!(
                (*low..=*high).contains(&measured),
                "nozzle {id} controller Z {measured} lies outside the configured Safe Z zone [{low}, {high}]"
            );
        }
        let coordinates = xy
            .into_iter()
            .zip([x_mm, y_mm])
            .map(|(id, target)| {
                let axis = &self.axes[&id];
                get(&id, axis)?;
                axis.coordinate(&id, target)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((first_id, coordinates))
    }

    /// Choose equivalent reported rotary coordinates with complete turns removed.
    #[cfg(feature = "controller")]
    pub(crate) fn rotation_rebase_at_safe_z(
        &self,
        driver: &str,
        report: &crate::controller::PositionReport,
    ) -> Result<Vec<AxisCoordinate>> {
        let reported_xy = |letter: &str| {
            report
                .axes
                .iter()
                .find(|axis| axis.letter == letter)
                .map(|axis| axis.coordinate)
                .with_context(|| format!("controller omitted {letter}"))
        };
        self.checked_xy_at_safe_z(driver, report, reported_xy("X")?, reported_xy("Y")?)?;
        let mut targets = Vec::new();
        for (id, axis) in &self.axes {
            let AxisKind::Controller {
                driver: owner,
                letter,
                low,
                high,
                ..
            } = &axis.kind
            else {
                continue;
            };
            if owner != driver || !matches!(axis.axis_type, AxisType::Rotation) {
                continue;
            }
            let mut matching = report.axes.iter().filter(|value| &value.axis_id == id);
            let before = matching
                .next()
                .with_context(|| format!("controller omitted {letter}"))?;
            ensure!(
                matching.next().is_none()
                    && before.letter == *letter
                    && before.unit == AxisUnit::Degrees
                    && before.coordinate.is_finite(),
                "invalid rotary coordinate report for {letter}"
            );
            let low = low.unwrap_or(-180.0);
            let high = high.unwrap_or(180.0);
            let original = before.coordinate;
            if (low..=high).contains(&original) {
                continue;
            }
            let mut target = original % 360.0;
            if target < low {
                target += ((low - target) / 360.0).ceil() * 360.0;
            }
            if target > high {
                target -= ((target - high) / 360.0).ceil() * 360.0;
            }
            ensure!(
                (low..=high).contains(&target),
                "axis {letter} has no equivalent coordinate within {low}°..{high}°"
            );
            targets.push(axis.coordinate(id, target)?);
        }
        targets.sort_unstable_by(|a, b| a.letter.cmp(&b.letter));
        Ok(targets)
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
        let to_nozzle_z = |coordinate| {
            expression.apply_stages(factor * coordinate + expression.offset) + mount.offsets.z_mm
        };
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
                    let direction = expression
                        .stages
                        .iter()
                        .fold(factor.signum(), |sign, stage| sign * stage.direction());
                    ensure!(
                        direction > 0.0,
                        "reversed Z axis requires both Safe Z bounds"
                    );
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
                ..Expression::default()
            },
            AxisKind::Linear { terms, offset } => {
                let mut expression = Expression {
                    offset: *offset,
                    ..Expression::default()
                };
                for (input, factor) in terms {
                    let mut input = self.expand(input, cache, stack)?;
                    if input.stages.is_empty() {
                        expression.offset += factor * input.offset;
                        for (id, amount) in input.terms {
                            *expression.terms.entry(id).or_insert(0.0) += factor * amount;
                        }
                    } else {
                        ensure!(
                            terms.len() == 1,
                            "linear transform {id} mixes nonlinear axes"
                        );
                        input.stages.push(UnaryTransform::Linear {
                            scale: *factor,
                            offset: *offset,
                        });
                        expression = input;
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
            AxisKind::CounterCam { input, cam } => {
                let mut expression = self.expand(input, cache, stack)?;
                expression.stages.push(UnaryTransform::Cam {
                    cam: *cam,
                    direction: 1.0,
                });
                expression
            }
            AxisKind::ClockwiseCam { counter } => {
                let axis = self
                    .axes
                    .get(counter)
                    .with_context(|| format!("unknown cam axis {counter}"))?;
                let AxisKind::CounterCam { input, cam } = &axis.kind else {
                    bail!("clockwise cam {id} must reference a counter-clockwise cam");
                };
                let mut expression = self.expand(input, cache, stack)?;
                expression.stages.push(UnaryTransform::Cam {
                    cam: *cam,
                    direction: -1.0,
                });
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
    fn from_model(model: &ReferenceAxis) -> Result<Self> {
        let axis_type = match model.axis_type.context("missing type attribute")? {
            ModelAxisType::X => AxisType::X,
            ModelAxisType::Y => AxisType::Y,
            ModelAxisType::Z => AxisType::Z,
            ModelAxisType::Rotation => AxisType::Rotation,
        };
        let kind = match model.kind {
            ModelAxisKind::Controller => {
                // Java's model migrates controller rotation axes before version
                // 2.0 to disabled soft limits. The motion preview keeps the
                // saved enabled limits for legacy files, matching prior Rust
                // behavior until migration is intentionally adopted.
                let legacy_version = model.saved_version < 2.0;
                let legacy_rotation = matches!(axis_type, AxisType::Rotation) && legacy_version;
                let low = if model.soft_limit_low_enabled {
                    Some(length_mm(model.soft_limit_low)?)
                } else if legacy_rotation && model.saved_soft_limit_low_enabled {
                    Some(length_mm(model.saved_soft_limit_low)?)
                } else {
                    None
                };
                let high = if model.soft_limit_high_enabled {
                    Some(length_mm(model.soft_limit_high)?)
                } else if legacy_rotation && model.saved_soft_limit_high_enabled {
                    Some(length_mm(model.saved_soft_limit_high)?)
                } else {
                    None
                };
                ensure!(
                    !low.zip(high).is_some_and(|(lo, hi)| lo > hi),
                    "reversed soft limits"
                );
                AxisKind::Controller {
                    driver: model
                        .driver_id
                        .clone()
                        .context("missing driver-id attribute")?,
                    letter: model.letter.clone().context("missing letter attribute")?,
                    low,
                    high,
                    limit_rotation: model.limit_rotation,
                    home: model
                        .home_coordinate_defined
                        .then(|| length_mm(model.home_coordinate))
                        .transpose()?,
                    safe_low: model
                        .safe_zone_low_enabled
                        .then(|| length_mm(model.safe_zone_low))
                        .transpose()?,
                    safe_high: model
                        .safe_zone_high_enabled
                        .then(|| length_mm(model.safe_zone_high))
                        .transpose()?,
                }
            }
            ModelAxisKind::Virtual => AxisKind::Virtual {
                home: length_mm(model.home_coordinate)?,
            },
            ModelAxisKind::Mapped => {
                let input_0 = length_mm(model.map_input_0)?;
                let input_1 = length_mm(model.map_input_1)?;
                let output_0 = length_mm(model.map_output_0)?;
                let output_1 = length_mm(model.map_output_1)?;
                let scale = (output_1 - output_0) / (input_1 - input_0);
                ensure!(scale.is_finite() && scale != 0.0, "degenerate mapped axis");
                AxisKind::Linear {
                    terms: vec![(
                        model
                            .input_axis_id
                            .clone()
                            .context("missing input-axis-id attribute")?,
                        scale,
                    )],
                    offset: output_0 - input_0 * scale,
                }
            }
            ModelAxisKind::LinearTransform => {
                let mut terms = Vec::new();
                for (name, input, factor) in [
                    (
                        "input-axis-X-id",
                        model.input_axis_x_id.as_deref(),
                        model.factor_x,
                    ),
                    (
                        "input-axis-Y-id",
                        model.input_axis_y_id.as_deref(),
                        model.factor_y,
                    ),
                    (
                        "input-axis-Z-id",
                        model.input_axis_z_id.as_deref(),
                        model.factor_z,
                    ),
                    (
                        "input-axis-rotation-id",
                        model.input_axis_rotation_id.as_deref(),
                        model.factor_rotation,
                    ),
                ] {
                    ensure!(factor.is_finite(), "non-finite factor");
                    if factor != 0.0 {
                        let input = input.with_context(|| format!("missing {name}"))?;
                        terms.push((input.to_owned(), factor));
                    }
                }
                AxisKind::Linear {
                    terms,
                    offset: length_mm(model.offset)?,
                }
            }
            ModelAxisKind::CamCounterClockwise => {
                let radius_mm = length_mm(model.cam_radius)?;
                let arms_angle_deg = model.cam_arms_angle;
                let wheel_offset_mm =
                    length_mm(model.cam_wheel_radius)? + length_mm(model.cam_wheel_gap)?;
                ensure!(
                    radius_mm > 0.0
                        && (0.0..=180.0).contains(&arms_angle_deg)
                        && wheel_offset_mm.is_finite(),
                    "invalid cam geometry"
                );
                AxisKind::CounterCam {
                    input: model
                        .input_axis_id
                        .clone()
                        .context("missing input-axis-id attribute")?,
                    cam: Cam {
                        arms_angle_deg,
                        radius_mm,
                        wheel_offset_mm,
                    },
                }
            }
            ModelAxisKind::CamClockwise => AxisKind::ClockwiseCam {
                counter: model
                    .input_axis_id
                    .clone()
                    .context("missing input-axis-id attribute")?,
            },
            ModelAxisKind::Other => {
                let class = model
                    .class_name
                    .as_deref()
                    .context("<axis> requires class")?;
                AxisKind::Unsupported(class.rsplit('.').next().unwrap_or_default().to_owned())
            }
        };
        Ok(Self {
            kind,
            name: model.name.clone().unwrap_or_else(|| model.id.clone()),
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

impl Expression {
    fn apply_stages(&self, mut value: f64) -> f64 {
        for stage in &self.stages {
            value = match stage {
                UnaryTransform::Linear { scale, offset } => scale * value + offset,
                UnaryTransform::Cam { cam, direction } => cam.height(value * direction),
            };
        }
        value
    }

    fn invert_stages(&self, mut value: f64) -> Result<f64> {
        for stage in self.stages.iter().rev() {
            value = match stage {
                UnaryTransform::Linear { scale, offset } => (value - offset) / scale,
                UnaryTransform::Cam { cam, direction } => cam.angle(value)? * direction,
            };
        }
        Ok(value)
    }
}

impl UnaryTransform {
    fn direction(self) -> f64 {
        match self {
            Self::Linear { scale, .. } => scale.signum(),
            Self::Cam { direction, .. } => direction,
        }
    }
}

impl Cam {
    const CUTOFF_DEG: f64 = 89.99;
    const EXTENSION_SLOPE: f64 = 0.0001 / 180.0;

    fn height(self, angle_deg: f64) -> f64 {
        let shifted = angle_deg + 90.0 - self.arms_angle_deg / 2.0;
        let cutoff_sine = Self::CUTOFF_DEG.to_radians().sin();
        let displacement = if shifted.abs() >= Self::CUTOFF_DEG {
            let extended = cutoff_sine + (shifted.abs() - Self::CUTOFF_DEG) * Self::EXTENSION_SLOPE;
            extended.copysign(shifted)
        } else {
            shifted.to_radians().sin()
        };
        self.wheel_offset_mm + self.radius_mm * displacement
    }

    fn angle(self, height_mm: f64) -> Result<f64> {
        let displacement = (height_mm - self.wheel_offset_mm) / self.radius_mm;
        let cutoff_sine = Self::CUTOFF_DEG.to_radians().sin();
        let shifted = if displacement.abs() >= cutoff_sine {
            let extended =
                Self::CUTOFF_DEG + (displacement.abs() - cutoff_sine) / Self::EXTENSION_SLOPE;
            extended.copysign(displacement)
        } else {
            displacement.asin().to_degrees()
        };
        let angle = shifted - (90.0 - self.arms_angle_deg / 2.0);
        let limit = 180.0 - self.arms_angle_deg / 2.0;
        ensure!(
            angle.is_finite() && angle.abs() <= limit + 1e-8,
            "requested Z {height_mm} is outside the configured cam range"
        );
        Ok(angle.clamp(-limit, limit))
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

fn length_mm(length: Length) -> Result<f64> {
    match length.units() {
        Some(_) => Ok(length.convert_to_units(LengthUnit::Millimeters)?.value()),
        None => Ok(length.value()),
    }
}

fn pose_array(pose: Pose) -> [f64; 4] {
    [pose.x_mm, pose.y_mm, pose.z_mm, pose.rotation_deg]
}
