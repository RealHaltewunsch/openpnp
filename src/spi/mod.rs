//! Service Provider Interfaces for the OpenPnP machine model.
//!
//! This module ports the core contracts from `org.openpnp.spi`. Java uses
//! interface inheritance; Rust uses small traits composed from [`Identifiable`]
//! and [`Named`]. Collections return trait objects so a concrete machine can
//! hold different implementations without a closed enum. These traits describe
//! behavior only; implementations live in the machine and driver modules.
//!
//! Java `Location` values are represented by [`crate::geometry::Pose`] in
//! millimeters and degrees until a unit-aware `Location` replaces it.

pub mod concrete;

use std::path::Path;

use anyhow::Result;
use image::RgbImage;

use crate::{
    geometry::Pose,
    model::{Identifiable, LengthUnit, Named},
};

/// Machine-wide controller and hardware operations.
///
/// Maps to `org.openpnp.spi.Machine`. Listeners and Swing configuration
/// wizards are omitted from the Rust core contract.
pub trait Machine: Identifiable + Named {
    fn axes(&self) -> Vec<&dyn Axis>;
    fn axis(&self, id: &str) -> Option<&dyn Axis>;
    fn heads(&self) -> Vec<&dyn Head>;
    fn head(&self, id: &str) -> Option<&dyn Head>;
    fn feeders(&self) -> Vec<&dyn Feeder>;
    fn feeder(&self, id: &str) -> Option<&dyn Feeder>;
    fn cameras(&self) -> Vec<&dyn Camera>;
    fn camera(&self, id: &str) -> Option<&dyn Camera>;
    fn actuators(&self) -> Vec<&dyn Actuator>;
    fn drivers(&self) -> Vec<&dyn Driver>;

    fn home(&mut self) -> Result<()>;
    fn is_enabled(&self) -> bool;
    fn is_homed(&self) -> bool;
    fn set_homed(&mut self, homed: bool);
    fn set_enabled(&mut self, enabled: bool) -> Result<()>;
}

/// A head carrying nozzles, cameras and actuators.
///
/// Maps to `org.openpnp.spi.Head`.
pub trait Head: Identifiable + Named {
    fn machine_id(&self) -> &str;
    fn nozzles(&self) -> Vec<&dyn Nozzle>;
    fn nozzle(&self, id: &str) -> Option<&dyn Nozzle>;
    fn cameras(&self) -> Vec<&dyn Camera>;
    fn actuators(&self) -> Vec<&dyn Actuator>;

    fn move_to_safe_z(&mut self, speed: Option<f64>) -> Result<()>;
    fn is_carrying_part(&self) -> bool;
    fn max_part_speed(&self) -> f64;
}

/// Direction in which a camera looks relative to the machine.
///
/// Maps to `org.openpnp.spi.Camera.Looking`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Looking {
    Up,
    Down,
}

/// An image producer mounted on the machine or a head.
///
/// Maps to `org.openpnp.spi.Camera`. Calibration, transforms and vision
/// providers remain separate modules; this contract covers identity and
/// frame capture.
pub trait Camera: Identifiable + Named {
    fn looking(&self) -> Looking;
    fn width(&self) -> u32;
    fn height(&self) -> u32;
    fn capture(&mut self) -> Result<RgbImage>;
}

/// A part source that can feed and retract parts.
///
/// Maps to `org.openpnp.spi.Feeder`.
pub trait Feeder: Identifiable + Named {
    fn is_enabled(&self) -> bool;
    fn set_enabled(&mut self, enabled: bool);
    fn part_id(&self) -> Option<&str>;
    fn pick_location(&self) -> Result<Pose>;
    fn feed(&mut self, nozzle: &mut dyn Nozzle) -> Result<()>;
    fn post_pick(&mut self, nozzle: &mut dyn Nozzle) -> Result<()>;
    fn can_take_back_part(&self) -> bool;
    fn feed_retry_count(&self) -> u32;
    fn pick_retry_count(&self) -> u32;
}

/// Axis role in the machine coordinate system.
///
/// Maps to `org.openpnp.spi.Axis.Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisType {
    X,
    Y,
    Z,
    Rotation,
}

/// A single machine axis.
///
/// Maps to `org.openpnp.spi.Axis`.
pub trait Axis: Identifiable + Named {
    fn axis_type(&self) -> AxisType;
    fn coordinate(&self) -> f64;
    fn set_coordinate(&mut self, coordinate: f64) -> Result<()>;
}

/// A motion/driver backend.
///
/// Maps to `org.openpnp.spi.Driver`. G-code rendering and serial transport
/// stay in their dedicated modules; this is the machine-facing contract.
pub trait Driver: Identifiable + Named {
    fn units(&self) -> LengthUnit;
    fn home(&mut self, machine: &mut dyn Machine) -> Result<()>;
    fn set_enabled(&mut self, enabled: bool) -> Result<()>;
    fn is_motion_pending(&self) -> bool;
}

/// Value passed to an actuator.
#[derive(Clone, Debug, PartialEq)]
pub enum ActuatorValue {
    Boolean(bool),
    Double(f64),
    Text(String),
}

/// A switchable or numeric machine output.
///
/// Maps to `org.openpnp.spi.Actuator`.
pub trait Actuator: Identifiable + Named {
    fn driver_id(&self) -> Option<&str>;
    fn actuate(&mut self, value: ActuatorValue) -> Result<()>;
    fn read(&self) -> Result<String>;
}

/// Pick-to-place rotation behavior.
///
/// Maps to `org.openpnp.spi.Nozzle.RotationMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotationMode {
    AbsolutePartAngle,
    PlacementAngle,
    MinimalRotation,
    LimitedArticulation,
}

/// A tool that picks and places parts.
///
/// Maps to `org.openpnp.spi.Nozzle`. Feeder and part references use IDs so
/// the contract stays free of ownership cycles.
pub trait Nozzle: Identifiable + Named {
    fn head_id(&self) -> &str;
    fn rotation_mode(&self) -> RotationMode;
    fn loaded_tip_id(&self) -> Option<&str>;
    fn part_id(&self) -> Option<&str>;
    fn move_to_pick_location(&mut self, feeder_id: &str) -> Result<()>;
    fn pick(&mut self, part_id: &str, feeder_id: &str) -> Result<()>;
    fn move_to_placement_location(&mut self, location: Pose, part_id: Option<&str>) -> Result<()>;
    fn place(&mut self) -> Result<()>;
    fn load_tip(&mut self, tip_id: &str, with_calibration: bool) -> Result<()>;
    fn unload_tip(&mut self) -> Result<()>;
}

/// A single pick result from a vision provider.
///
/// Mirrors `org.openpnp.spi.VisionProvider.TemplateMatch`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TemplateMatch {
    pub location: Pose,
    pub score: f64,
}

/// Vision provider attached to a camera.
///
/// Maps to `org.openpnp.spi.VisionProvider`. Camera capture stays in
/// [`Camera`]; this contract covers template matching and camera binding.
pub trait VisionProvider {
    fn camera_id(&self) -> Option<&str>;
    fn set_camera(&mut self, camera_id: &str);
    fn template_matches(&mut self, template: &RgbImage) -> Result<Vec<TemplateMatch>>;
}

/// Bottom/part alignment engine.
///
/// Maps to `org.openpnp.spi.PartAlignment`. Placement types live in the job
/// module; this core contract keeps the engine identity and lifecycle.
pub trait PartAlignment: Named {
    fn is_enabled(&self) -> bool;
    fn can_handle(&self, part_id: &str) -> Result<bool>;
}

/// Job processor lifecycle.
///
/// Maps to `org.openpnp.spi.JobProcessor`. Implementations own job state; the
/// interface exposes the Java start/step/abort lifecycle.
pub trait JobProcessor {
    fn initialize(&mut self, job_path: &Path, machine: &mut dyn Machine) -> Result<()>;
    fn next(&mut self) -> Result<bool>;
    fn is_stepping_to_next_motion(&self) -> bool;
    fn abort(&mut self) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use anyhow::{Result, bail};
    use image::{Rgb, RgbImage};

    use super::{
        Actuator, ActuatorValue, Axis, AxisType, Camera, Driver, Feeder, Head, JobProcessor,
        Looking, Machine, Nozzle, PartAlignment, RotationMode, VisionProvider,
    };
    use crate::{
        geometry::Pose,
        model::{LengthUnit, Named},
        spi::Identifiable,
    };

    #[derive(Default)]
    struct TestMachine {
        enabled: bool,
        homed: bool,
    }

    impl Identifiable for TestMachine {
        fn id(&self) -> &str {
            "M1"
        }
    }
    impl Named for TestMachine {
        fn name(&self) -> &str {
            "Test Machine"
        }
        fn set_name(&mut self, _: String) {}
    }
    impl Machine for TestMachine {
        fn axes(&self) -> Vec<&dyn Axis> {
            Vec::new()
        }
        fn axis(&self, _: &str) -> Option<&dyn Axis> {
            None
        }
        fn heads(&self) -> Vec<&dyn Head> {
            Vec::new()
        }
        fn head(&self, _: &str) -> Option<&dyn Head> {
            None
        }
        fn feeders(&self) -> Vec<&dyn Feeder> {
            Vec::new()
        }
        fn feeder(&self, _: &str) -> Option<&dyn Feeder> {
            None
        }
        fn cameras(&self) -> Vec<&dyn Camera> {
            Vec::new()
        }
        fn camera(&self, _: &str) -> Option<&dyn Camera> {
            None
        }
        fn actuators(&self) -> Vec<&dyn Actuator> {
            Vec::new()
        }
        fn drivers(&self) -> Vec<&dyn Driver> {
            Vec::new()
        }
        fn home(&mut self) -> Result<()> {
            self.homed = true;
            Ok(())
        }
        fn is_enabled(&self) -> bool {
            self.enabled
        }
        fn is_homed(&self) -> bool {
            self.homed
        }
        fn set_homed(&mut self, homed: bool) {
            self.homed = homed;
        }
        fn set_enabled(&mut self, enabled: bool) -> Result<()> {
            self.enabled = enabled;
            Ok(())
        }
    }

    struct TestAxis;
    impl Identifiable for TestAxis {
        fn id(&self) -> &str {
            "X"
        }
    }
    impl Named for TestAxis {
        fn name(&self) -> &str {
            "X"
        }
        fn set_name(&mut self, _: String) {}
    }
    impl Axis for TestAxis {
        fn axis_type(&self) -> AxisType {
            AxisType::X
        }
        fn coordinate(&self) -> f64 {
            0.0
        }
        fn set_coordinate(&mut self, _: f64) -> Result<()> {
            Ok(())
        }
    }

    struct TestNozzle;
    impl Identifiable for TestNozzle {
        fn id(&self) -> &str {
            "N1"
        }
    }
    impl Named for TestNozzle {
        fn name(&self) -> &str {
            "N1"
        }
        fn set_name(&mut self, _: String) {}
    }
    impl Nozzle for TestNozzle {
        fn head_id(&self) -> &str {
            "H1"
        }
        fn rotation_mode(&self) -> RotationMode {
            RotationMode::MinimalRotation
        }
        fn loaded_tip_id(&self) -> Option<&str> {
            None
        }
        fn part_id(&self) -> Option<&str> {
            None
        }
        fn move_to_pick_location(&mut self, _: &str) -> Result<()> {
            Ok(())
        }
        fn pick(&mut self, _: &str, _: &str) -> Result<()> {
            Ok(())
        }
        fn move_to_placement_location(&mut self, _: Pose, _: Option<&str>) -> Result<()> {
            Ok(())
        }
        fn place(&mut self) -> Result<()> {
            Ok(())
        }
        fn load_tip(&mut self, _: &str, _: bool) -> Result<()> {
            Ok(())
        }
        fn unload_tip(&mut self) -> Result<()> {
            Ok(())
        }
    }

    struct TestCamera;
    impl Identifiable for TestCamera {
        fn id(&self) -> &str {
            "C1"
        }
    }
    impl Named for TestCamera {
        fn name(&self) -> &str {
            "Top"
        }
        fn set_name(&mut self, _: String) {}
    }
    impl Camera for TestCamera {
        fn looking(&self) -> Looking {
            Looking::Down
        }
        fn width(&self) -> u32 {
            1
        }
        fn height(&self) -> u32 {
            1
        }
        fn capture(&mut self) -> Result<RgbImage> {
            Ok(RgbImage::from_pixel(1, 1, Rgb([0, 0, 0])))
        }
    }

    struct TestActuator;
    impl Identifiable for TestActuator {
        fn id(&self) -> &str {
            "A1"
        }
    }
    impl Named for TestActuator {
        fn name(&self) -> &str {
            "Light"
        }
        fn set_name(&mut self, _: String) {}
    }
    impl Actuator for TestActuator {
        fn driver_id(&self) -> Option<&str> {
            None
        }
        fn actuate(&mut self, _: ActuatorValue) -> Result<()> {
            Ok(())
        }
        fn read(&self) -> Result<String> {
            Ok("0".to_owned())
        }
    }

    struct TestDriver(LengthUnit);
    impl Identifiable for TestDriver {
        fn id(&self) -> &str {
            "D1"
        }
    }
    impl Named for TestDriver {
        fn name(&self) -> &str {
            "Driver"
        }
        fn set_name(&mut self, _: String) {}
    }
    impl Driver for TestDriver {
        fn units(&self) -> LengthUnit {
            self.0
        }
        fn home(&mut self, _: &mut dyn Machine) -> Result<()> {
            Ok(())
        }
        fn set_enabled(&mut self, _: bool) -> Result<()> {
            Ok(())
        }
        fn is_motion_pending(&self) -> bool {
            false
        }
    }

    struct TestFeeder;
    impl Identifiable for TestFeeder {
        fn id(&self) -> &str {
            "F1"
        }
    }
    impl Named for TestFeeder {
        fn name(&self) -> &str {
            "Tray"
        }
        fn set_name(&mut self, _: String) {}
    }
    impl Feeder for TestFeeder {
        fn is_enabled(&self) -> bool {
            true
        }
        fn set_enabled(&mut self, _: bool) {}
        fn part_id(&self) -> Option<&str> {
            None
        }
        fn pick_location(&self) -> Result<Pose> {
            Ok(Pose::default())
        }
        fn feed(&mut self, _: &mut dyn Nozzle) -> Result<()> {
            Ok(())
        }
        fn post_pick(&mut self, _: &mut dyn Nozzle) -> Result<()> {
            Ok(())
        }
        fn can_take_back_part(&self) -> bool {
            false
        }
        fn feed_retry_count(&self) -> u32 {
            0
        }
        fn pick_retry_count(&self) -> u32 {
            0
        }
    }

    struct TestHead;
    impl Identifiable for TestHead {
        fn id(&self) -> &str {
            "H1"
        }
    }
    impl Named for TestHead {
        fn name(&self) -> &str {
            "Head"
        }
        fn set_name(&mut self, _: String) {}
    }
    impl Head for TestHead {
        fn machine_id(&self) -> &str {
            "M1"
        }
        fn nozzles(&self) -> Vec<&dyn Nozzle> {
            Vec::new()
        }
        fn nozzle(&self, _: &str) -> Option<&dyn Nozzle> {
            None
        }
        fn cameras(&self) -> Vec<&dyn Camera> {
            Vec::new()
        }
        fn actuators(&self) -> Vec<&dyn Actuator> {
            Vec::new()
        }
        fn move_to_safe_z(&mut self, _: Option<f64>) -> Result<()> {
            Ok(())
        }
        fn is_carrying_part(&self) -> bool {
            false
        }
        fn max_part_speed(&self) -> f64 {
            1.0
        }
    }

    struct TestVision;
    impl VisionProvider for TestVision {
        fn camera_id(&self) -> Option<&str> {
            None
        }
        fn set_camera(&mut self, _: &str) {}
        fn template_matches(&mut self, _: &RgbImage) -> Result<Vec<super::TemplateMatch>> {
            Ok(Vec::new())
        }
    }

    struct TestAlignment;
    impl Named for TestAlignment {
        fn name(&self) -> &str {
            "Bottom"
        }
        fn set_name(&mut self, _: String) {}
    }
    impl PartAlignment for TestAlignment {
        fn is_enabled(&self) -> bool {
            true
        }
        fn can_handle(&self, _: &str) -> Result<bool> {
            Ok(true)
        }
    }

    struct TestProcessor;
    impl JobProcessor for TestProcessor {
        fn initialize(&mut self, _: &Path, _: &mut dyn Machine) -> Result<()> {
            Ok(())
        }
        fn next(&mut self) -> Result<bool> {
            bail!("no job loaded")
        }
        fn is_stepping_to_next_motion(&self) -> bool {
            false
        }
        fn abort(&mut self) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn core_traits_are_object_safe_and_usable() {
        let mut machine = TestMachine::default();
        let machine_object: &mut dyn Machine = &mut machine;
        machine_object.set_enabled(true).unwrap();
        machine_object.home().unwrap();
        assert!(machine_object.is_enabled());
        assert!(machine_object.is_homed());

        let mut nozzle = TestNozzle;
        let mut feeder = TestFeeder;
        feeder.feed(&mut nozzle).unwrap();
        assert_eq!(nozzle.rotation_mode(), RotationMode::MinimalRotation);

        let mut axis = TestAxis;
        axis.set_coordinate(1.0).unwrap();
        assert_eq!(axis.axis_type(), AxisType::X);

        let camera: &mut dyn Camera = &mut TestCamera;
        assert_eq!(camera.looking(), Looking::Down);
        assert_eq!(camera.capture().unwrap().dimensions(), (1, 1));

        let actuator: &mut dyn Actuator = &mut TestActuator;
        actuator.actuate(ActuatorValue::Boolean(true)).unwrap();
        assert_eq!(actuator.read().unwrap(), "0");

        let mut driver = TestDriver(LengthUnit::Millimeters);
        driver.set_enabled(true).unwrap();
        assert_eq!(driver.units(), LengthUnit::Millimeters);

        let head: &mut dyn Head = &mut TestHead;
        head.move_to_safe_z(None).unwrap();

        let mut vision = TestVision;
        vision.set_camera("C1");
        assert!(
            vision
                .template_matches(&RgbImage::new(1, 1))
                .unwrap()
                .is_empty()
        );

        let alignment = TestAlignment;
        assert!(alignment.can_handle("R1").unwrap());

        let mut processor = TestProcessor;
        assert!(processor.next().is_err());
    }
}
