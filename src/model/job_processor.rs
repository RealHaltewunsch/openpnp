//! PnP job-processor configuration model ported from
//! `org.openpnp.machine.reference.ReferencePnpJobProcessor` and its nested
//! planners.
//!
//! The model covers the saved optional attributes of the job processor and its
//! planner element. Runtime job processing and planning algorithms stay in
//! their own modules.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use crate::xml::{self, Element};

/// Saved `job-order` hint.
///
/// Mirrors `ReferencePnpJobProcessor.JobOrderHint`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JobOrderHint {
    Part,
    PartHeight,
    PartBoard,
    HeightPartBoard,
    BoardPart,
    PickLocation,
    PickPlaceLocation,
    #[default]
    NozzleTips,
    NozzleTipsByFlexibility,
    Unsorted,
}

impl JobOrderHint {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Part" => Ok(Self::Part),
            "PartHeight" => Ok(Self::PartHeight),
            "PartBoard" => Ok(Self::PartBoard),
            "HeightPartBoard" => Ok(Self::HeightPartBoard),
            "BoardPart" => Ok(Self::BoardPart),
            "PickLocation" => Ok(Self::PickLocation),
            "PickPlaceLocation" => Ok(Self::PickPlaceLocation),
            "NozzleTips" => Ok(Self::NozzleTips),
            "NozzleTipsByFlexibility" => Ok(Self::NozzleTipsByFlexibility),
            "Unsorted" => Ok(Self::Unsorted),
            other => bail!("invalid job-order {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Part => "Part",
            Self::PartHeight => "PartHeight",
            Self::PartBoard => "PartBoard",
            Self::HeightPartBoard => "HeightPartBoard",
            Self::BoardPart => "BoardPart",
            Self::PickLocation => "PickLocation",
            Self::PickPlaceLocation => "PickPlaceLocation",
            Self::NozzleTips => "NozzleTips",
            Self::NozzleTipsByFlexibility => "NozzleTipsByFlexibility",
            Self::Unsorted => "Unsorted",
        }
    }
}

/// Saved planner strategy.
///
/// Mirrors `org.openpnp.spi.PnpJobPlanner.Strategy`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JobPlannerStrategy {
    #[default]
    Minimize,
    StartAsPlanned,
    FullyAsPlanned,
}

impl JobPlannerStrategy {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "Minimize" => Ok(Self::Minimize),
            "StartAsPlanned" => Ok(Self::StartAsPlanned),
            "FullyAsPlanned" => Ok(Self::FullyAsPlanned),
            other => bail!("invalid planner strategy {other:?}"),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minimize => "Minimize",
            Self::StartAsPlanned => "StartAsPlanned",
            Self::FullyAsPlanned => "FullyAsPlanned",
        }
    }
}

/// Saved `<planner>` element inside `<pnp-job-processor>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobPlanner {
    pub class_name: Option<String>,
    pub strategy: JobPlannerStrategy,
}

/// Saved `<pnp-job-processor>` entry from `machine.xml`.
///
/// Fields mirror the persisted attributes of `ReferencePnpJobProcessor`.
/// Unknown elements and class names remain readable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferencePnpJobProcessor {
    pub class_name: Option<String>,
    pub job_order: JobOrderHint,
    pub max_vision_retries: i32,
    pub max_placement_retries: i32,
    pub feeder_fault_limit: i32,
    pub feeder_fault_window_size: i32,
    pub stepping_to_next_motion: bool,
    pub optimize_multiple_nozzles: bool,
    pub allow_immediate_nozzle_tip_calibration: bool,
    pub fiducial_level: i32,
    pub pre_rotate_all_nozzles: bool,
    pub planner: Option<JobPlanner>,
}

impl Default for ReferencePnpJobProcessor {
    fn default() -> Self {
        Self {
            class_name: None,
            job_order: JobOrderHint::NozzleTips,
            max_vision_retries: 3,
            max_placement_retries: 5,
            feeder_fault_limit: 3,
            feeder_fault_window_size: 6,
            stepping_to_next_motion: true,
            optimize_multiple_nozzles: true,
            allow_immediate_nozzle_tip_calibration: false,
            fiducial_level: 1,
            pre_rotate_all_nozzles: true,
            planner: None,
        }
    }
}

impl ReferencePnpJobProcessor {
    /// Parse a standalone `<pnp-job-processor>` document.
    pub fn from_xml(source: &str) -> Result<Self> {
        xml::parse_source(
            Path::new("pnp-job-processor.xml"),
            source,
            "pnp-job-processor",
            Self::parse,
        )
    }

    pub(crate) fn parse(entry: Element<'_, '_>) -> Result<Self> {
        let class_name = optional_attr(entry, &["class"]);
        let job_order = match attr_any(entry, &["job-order", "jobOrder"]) {
            Some(value) => JobOrderHint::parse(value)?,
            None => JobOrderHint::default(),
        };
        let max_vision_retries =
            int_attr_any(entry, &["max-vision-retries", "maxVisionRetries"], 3)?;
        ensure!(
            max_vision_retries >= 0,
            "max-vision-retries must not be negative"
        );
        let max_placement_retries =
            int_attr_any(entry, &["max-placement-retries", "maxPlacementRetries"], 5)?;
        ensure!(
            max_placement_retries >= 0,
            "max-placement-retries must not be negative"
        );
        let feeder_fault_limit =
            int_attr_any(entry, &["feeder-fault-limit", "feederFaultLimit"], 3)?;
        ensure!(
            feeder_fault_limit >= 0,
            "feeder-fault-limit must not be negative"
        );
        let feeder_fault_window_size = int_attr_any(
            entry,
            &["feeder-fault-window-size", "feederFaultWindowSize"],
            6,
        )?;
        ensure!(
            feeder_fault_window_size >= 0,
            "feeder-fault-window-size must not be negative"
        );
        let fiducial_level = int_attr_any(entry, &["fiducial-level", "fiducialLevel"], 1)?;
        ensure!(fiducial_level >= 0, "fiducial-level must not be negative");
        let planner = entry
            .children()
            .find(|node| node.is_element() && node.has_tag_name("planner"))
            .map(parse_planner)
            .transpose()?;
        Ok(Self {
            class_name,
            job_order,
            max_vision_retries,
            max_placement_retries,
            feeder_fault_limit,
            feeder_fault_window_size,
            stepping_to_next_motion: bool_attr_any(
                entry,
                &["stepping-to-next-motion", "steppingToNextMotion"],
                true,
            )?,
            optimize_multiple_nozzles: bool_attr_any(
                entry,
                &["optimize-multiple-nozzles", "optimizeMultipleNozzles"],
                true,
            )?,
            allow_immediate_nozzle_tip_calibration: bool_attr_any(
                entry,
                &[
                    "allow-immediate-nozzle-tip-calibration",
                    "allowImmediateNozzleTipCalibration",
                ],
                false,
            )?,
            fiducial_level,
            pre_rotate_all_nozzles: bool_attr_any(
                entry,
                &["pre-rotate-all-nozzles", "preRotateAllNozzles"],
                true,
            )?,
            planner,
        })
    }
}

fn parse_planner(entry: Element<'_, '_>) -> Result<JobPlanner> {
    let strategy = match attr_any(entry, &["strategy"]) {
        Some(value) => JobPlannerStrategy::parse(value)?,
        None => JobPlannerStrategy::default(),
    };
    Ok(JobPlanner {
        class_name: optional_attr(entry, &["class"]),
        strategy,
    })
}

fn attr_any<'a>(node: Element<'a, '_>, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| node.attribute(*name))
}

fn optional_attr(node: Element<'_, '_>, names: &[&str]) -> Option<String> {
    attr_any(node, names)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn bool_attr_any(node: Element<'_, '_>, names: &[&str], fallback: bool) -> Result<bool> {
    match attr_any(node, names) {
        Some(value) => xml::boolean(value).with_context(|| format!("invalid {}", names[0])),
        None => Ok(fallback),
    }
}

fn int_attr_any(node: Element<'_, '_>, names: &[&str], fallback: i32) -> Result<i32> {
    let Some(raw) = attr_any(node, names) else {
        return Ok(fallback);
    };
    raw.trim()
        .parse::<i32>()
        .with_context(|| format!("invalid {} {raw:?}", names[0]))
}
