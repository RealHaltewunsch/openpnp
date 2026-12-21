//! Core OpenPnP domain model types.
//!
//! The Java model lives in `org.openpnp.model`. This module starts the Rust
//! port with the shared concepts needed by the configuration, SPI and future
//! machine implementations. Existing geometry uses [`crate::geometry::Pose`]
//! with millimeter values; [`Length`] keeps the unit of a value until a caller
//! explicitly converts it, matching Java's `org.openpnp.model.Length`.

mod actuator;
mod area;
mod axis;
mod board;
mod camera;
mod driver;
mod fiducial;
mod footprint;
mod head;
mod job;
mod job_processor;
mod location;
mod machine;
mod nozzle;
mod nozzle_tip;
mod package;
mod panel;
mod part;
mod placement;
mod point;
mod rectangle;
mod units;
mod vision_settings;

pub use actuator::{
    ActuatorCoordination, ActuatorInterlockMonitor, ActuatorInterlockType, ActuatorProfile,
    ActuatorProfileValue, ActuatorProfiles, ActuatorState, ActuatorValueType,
    MachineStateActuation, ReferenceActuator,
};
pub use area::{Area, AreaUnit};
pub use axis::{AxisKind, AxisType, BacklashCompensationMethod, LengthSyntax, ReferenceAxis};
pub use board::{Board, BoardPad, BoardPadShape, BoardPadType};
pub use camera::{
    CameraAdvancedCalibration, CameraBackgroundScenario, CameraCaptureProperty,
    CameraLensCalibration, CameraLooking, CameraSettleMethod, FocusSensingMethod, ReferenceCamera,
};
pub use driver::{
    DriverCommand, DriverCommandType, DriverCommunications, DriverLineEnding,
    DriverMotionControlType, DriverSerialSettings, DriverSimulatedSettings, DriverTcpSettings,
    ReferenceDriver, SerialDataBits, SerialFlowControl, SerialParity, SerialStopBits,
};
pub use fiducial::Fiducial;
pub use footprint::{Footprint, Pad};
pub use head::{NozzleSolution, ReferenceHead, VacuumPumpControl, VisualHomingMethod};
pub(crate) use job::ID_SEPARATOR;
pub use job::{Job, JobErrorHandling, LegacyJobLocation};
pub use job_processor::{JobOrderHint, JobPlanner, JobPlannerStrategy, ReferencePnpJobProcessor};
pub use location::Location;
pub use machine::ReferenceMachine;
pub use nozzle::{NozzleRotationMode, ReferenceNozzle};
pub use nozzle_tip::{
    BackgroundCalibrationMethod, CalibrationPipeline, CalibrationPipelineStage, NozzleTip,
    NozzleTipCalibration, RecalibrationTrigger, RunoutCompensationAlgorithm,
    RunoutCompensationRecord, VacuumMeasurementMethod, VisionCalibration, VisionCalibrationTrigger,
    ZCalibrationTrigger,
};
pub use package::Package;
pub use panel::{HolderKind, HolderLocation, Panel};
pub use part::Part;
pub use placement::{ErrorHandling, Placement, PlacementType};
pub use point::Point;
pub use rectangle::Rectangle;
pub use units::{Length, LengthUnit};
pub use vision_settings::{
    BottomVisionSettings, CvPipeline, CvStage, FiducialVisionSettings, MaxRotation,
    PartSizeCheckMethod, PipelineAttribute, PipelineColor, PipelineLocation, PipelineObject,
    PipelineParameterAssignment, PipelineProperty, PipelinePropertyKind, PipelineStage,
    PipelineValue, PipelineXmlNode, PreRotateUsage, VisionPipeline, VisionSettings,
    VisionSettingsKind,
};

/// An object with a stable OpenPnP identifier.
///
/// Mirrors `org.openpnp.model.Identifiable`.
pub trait Identifiable {
    fn id(&self) -> &str;
}

/// An object with a user-visible name.
///
/// Mirrors `org.openpnp.model.Named`.
pub trait Named {
    fn name(&self) -> &str;
    fn set_name(&mut self, name: String);
}
