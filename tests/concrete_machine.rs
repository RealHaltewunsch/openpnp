use std::fs;
use std::path::Path;

use openpnp::configuration::Configuration;
use openpnp::model::{Identifiable, LengthUnit, Named};
use openpnp::spi::concrete::ConfigMachine;
use openpnp::spi::{
    Actuator, ActuatorValue, Axis, AxisType, Camera, Driver, Feeder, Head, Looking, Machine,
    Nozzle, RotationMode,
};

fn fixture() -> Configuration {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    Configuration::load(directory).unwrap()
}

fn is_unavailable(error: &anyhow::Error) -> bool {
    error.to_string().contains("not available")
}

#[test]
fn builds_machine_components_from_the_loaded_configuration() {
    let configuration = fixture();
    let mut machine = ConfigMachine::from_configuration(&configuration);

    assert_eq!(machine.id(), "machine");
    assert_eq!(machine.name(), "OpenPnP Machine");
    assert_eq!(
        machine.configured_class_name(),
        Some("org.openpnp.machine.reference.ReferenceMachine")
    );

    let drivers: Vec<_> = machine.drivers();
    assert_eq!(drivers.len(), 1);
    assert_eq!(drivers[0].id(), "driver-0");
    assert_eq!(drivers[0].units(), LengthUnit::Millimeters);
    assert!(!drivers[0].is_motion_pending());

    let heads: Vec<_> = machine.heads();
    assert_eq!(heads.len(), 1);
    assert_eq!(heads[0].id(), "H1");
    assert_eq!(heads[0].name(), "H1");
    assert_eq!(heads[0].machine_id(), "machine");
    assert!(!heads[0].is_carrying_part());
    assert_eq!(heads[0].max_part_speed(), 1.0);
    let nozzles: Vec<_> = heads[0].nozzles();
    assert_eq!(nozzles.len(), 2);
    assert_eq!(nozzles[0].id(), "N1");
    assert_eq!(nozzles[0].head_id(), "H1");
    assert_eq!(nozzles[0].rotation_mode(), RotationMode::MinimalRotation);
    assert_eq!(nozzles[0].loaded_tip_id(), None);
    assert_eq!(nozzles[0].part_id(), None);
    drop(nozzles);
    assert!(heads[0].nozzle("N2").is_some());
    assert!(heads[0].nozzle("missing").is_none());
    assert_eq!(heads[0].cameras().len(), 1);
    assert_eq!(heads[0].actuators().len(), 3);
    assert_eq!(machine.head("H1").unwrap().name(), "H1");
    assert!(machine.head("missing").is_none());
    drop(heads);

    let cameras: Vec<_> = machine.cameras();
    assert_eq!(cameras.len(), 1);
    assert_eq!(cameras[0].id(), "C2");
    assert_eq!(cameras[0].name(), "Bottom");
    assert_eq!(cameras[0].looking(), Looking::Up);
    drop(cameras);
    let head = machine.head_mut("H1").unwrap();
    let top = head.camera_mut("C1").unwrap();
    assert_eq!(top.name(), "Top");
    assert_eq!(top.looking(), Looking::Down);
    assert_eq!(top.width(), 640);
    assert_eq!(top.height(), 480);

    assert_eq!(machine.actuators().len(), 1);
    assert_eq!(machine.cameras().len(), 1);
    assert_eq!(
        machine.feeders().len(),
        configuration.machine_configuration().feeder_ids().count()
    );
    let feeder = machine.feeder("f0805-1k").unwrap();
    assert_eq!(feeder.id(), "f0805-1k");
    assert_eq!(feeder.name(), "f0805-1k");
    assert_eq!(feeder.part_id(), Some("R0805-1K"));
    assert!(feeder.is_enabled());
    assert_eq!(feeder.feed_retry_count(), 0);
    assert_eq!(feeder.pick_retry_count(), 0);
    assert!(!feeder.can_take_back_part());
    assert!(machine.feeder("missing").is_none());
}

#[test]
fn keeps_software_state_and_reports_missing_hardware_backend() {
    let configuration = fixture();
    let mut machine = ConfigMachine::from_configuration(&configuration);

    assert!(!machine.is_enabled());
    assert!(!machine.is_homed());
    machine.set_enabled(true).unwrap();
    machine.set_homed(true);
    assert!(machine.is_enabled());
    assert!(machine.is_homed());
    let error = machine.home().unwrap_err();
    assert!(is_unavailable(&error), "{error:#}");
    assert!(machine.is_homed());

    let driver = machine.driver_mut("driver-0").unwrap();
    assert!(is_unavailable(&driver.set_enabled(true).unwrap_err()));

    let head = machine.head_mut("H1").unwrap();
    assert!(is_unavailable(&head.move_to_safe_z(None).unwrap_err()));

    let head = machine.head_mut("H1").unwrap();
    let nozzle = head.nozzle_mut("N1").unwrap();
    assert!(is_unavailable(
        &nozzle.move_to_pick_location("f0805-1k").unwrap_err()
    ));
    assert!(is_unavailable(
        &nozzle.pick("R0805-1K", "f0805-1k").unwrap_err()
    ));
    assert!(is_unavailable(
        &nozzle
            .move_to_placement_location(Default::default(), Some("R0805-1K"))
            .unwrap_err()
    ));
    assert!(is_unavailable(&nozzle.place().unwrap_err()));
    assert!(is_unavailable(&nozzle.load_tip("NT1", false).unwrap_err()));
    assert!(is_unavailable(&nozzle.unload_tip().unwrap_err()));
    assert_eq!(nozzle.part_id(), None);
    assert_eq!(nozzle.loaded_tip_id(), None);

    let head = machine.head_mut("H1").unwrap();
    assert!(is_unavailable(
        &head.camera_mut("C1").unwrap().capture().unwrap_err()
    ));
    assert!(is_unavailable(
        &head
            .actuator_mut("A1")
            .unwrap()
            .actuate(ActuatorValue::Boolean(true))
            .unwrap_err()
    ));
    assert!(is_unavailable(
        &head.actuator_mut("A1").unwrap().read().unwrap_err()
    ));

    let camera = machine.camera_mut("C2").unwrap();
    assert!(is_unavailable(&camera.capture().unwrap_err()));

    let actuator = machine.actuator_mut("AL2").unwrap();
    assert_eq!(actuator.id(), "AL2");
    assert_eq!(actuator.name(), "LIGHT_BOTTOM");
    assert_eq!(actuator.driver_id(), None);
    assert!(is_unavailable(
        &actuator.actuate(ActuatorValue::Double(1.0)).unwrap_err()
    ));

    let feeder = machine.feeder_mut("f0805-1k").unwrap();
    assert!(is_unavailable(&feeder.pick_location().unwrap_err()));
    feeder.set_enabled(false);
    assert!(!feeder.is_enabled());
    assert_eq!(feeder.part_id(), Some("R0805-1K"));
}

#[test]
fn exposes_axes_and_fallback_ids_from_the_cam_machine_fixture() {
    let directory = tempfile::tempdir().unwrap();
    let fixture_directory = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::copy(
        fixture_directory.join("tests/fixtures/cam-machine.xml"),
        directory.path().join("machine.xml"),
    )
    .unwrap();
    fs::copy(
        fixture_directory.join("src/main/resources/config/parts.xml"),
        directory.path().join("parts.xml"),
    )
    .unwrap();
    fs::copy(
        fixture_directory.join("src/main/resources/config/packages.xml"),
        directory.path().join("packages.xml"),
    )
    .unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    let mut machine = ConfigMachine::from_configuration(&configuration);

    let axes: Vec<_> = machine.axes();
    assert_eq!(axes.len(), 3);
    assert_eq!(axes[0].id(), "motor");
    assert_eq!(axes[0].axis_type(), AxisType::Z);
    assert_eq!(axes[0].coordinate(), 0.0);
    drop(axes);
    assert!(machine.axis("missing").is_none());

    let axis = machine.axis_mut("motor").unwrap();
    assert!(
        axis.set_coordinate(12.5)
            .unwrap_err()
            .to_string()
            .contains("not available")
    );
    assert_eq!(axis.coordinate(), 0.0);
    assert_eq!(axis.driver_id(), Some("controller"));

    let head = machine.head("head-0").unwrap();
    assert_eq!(head.id(), "head-0");
    assert_eq!(head.name(), "head-0");
    let runout = head.nozzle("N1").unwrap();
    assert_eq!(runout.loaded_tip_id(), None);
    assert!(runout.part_id().is_none());
}
