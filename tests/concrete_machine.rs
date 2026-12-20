use std::fs;
use std::path::Path;

use openpnp::configuration::Configuration;
use openpnp::job::load_job;
use openpnp::model::{Identifiable, LengthUnit, Named};
use openpnp::runtime::{JobRun, PreviewOptions};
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
    assert_eq!(machine.configured_id(), "machine");
    assert_eq!(machine.configured_name(), "OpenPnP Machine");
    assert_eq!(
        machine.configured_class_name(),
        Some("org.openpnp.machine.reference.ReferenceMachine")
    );

    let drivers: Vec<_> = machine.drivers();
    assert_eq!(drivers.len(), 1);
    assert_eq!(drivers[0].id(), "driver-0");
    assert_eq!(drivers[0].units(), LengthUnit::Millimeters);
    assert!(!drivers[0].is_motion_pending());
    assert_eq!(machine.configured_drivers().len(), 1);
    assert_eq!(machine.configured_drivers()[0].configured_id(), "driver-0");
    assert!(!machine.configured_drivers()[0].configured_name().is_empty());
    assert_eq!(machine.configured_axes().len(), 0);

    let heads: Vec<_> = machine.heads();
    assert_eq!(heads.len(), 1);
    assert_eq!(heads[0].id(), "H1");
    assert_eq!(heads[0].name(), "H1");
    assert_eq!(heads[0].machine_id(), "machine");
    assert_eq!(machine.configured_heads().len(), 1);
    assert_eq!(machine.configured_heads()[0].configured_id(), "H1");
    assert_eq!(machine.configured_heads()[0].configured_name(), "H1");
    assert_eq!(
        machine.configured_heads()[0].configured_machine_id(),
        "machine"
    );
    assert_eq!(machine.configured_heads()[0].configured_nozzles().len(), 2);
    assert_eq!(machine.configured_heads()[0].configured_cameras().len(), 1);
    assert_eq!(
        machine.configured_heads()[0].configured_actuators().len(),
        3
    );
    assert!(!heads[0].is_carrying_part());
    assert_eq!(heads[0].max_part_speed(), 1.0);
    let nozzles: Vec<_> = heads[0].nozzles();
    assert_eq!(nozzles.len(), 2);
    assert_eq!(nozzles[0].id(), "N1");
    assert_eq!(nozzles[0].head_id(), "H1");
    assert_eq!(nozzles[0].rotation_mode(), RotationMode::MinimalRotation);
    assert_eq!(nozzles[0].loaded_tip_id(), None);
    assert_eq!(nozzles[0].part_id(), None);
    let configured_nozzle = &machine.configured_heads()[0].configured_nozzles()[0];
    assert_eq!(configured_nozzle.configured_loaded_tip(), None);
    assert_eq!(configured_nozzle.configured_part_id(), None);
    assert_eq!(configured_nozzle.configured_id(), "N1");
    assert_eq!(configured_nozzle.configured_name(), "N1");
    assert_eq!(configured_nozzle.compatible_tip_ids().len(), 3);
    assert!(configured_nozzle.changer_enabled());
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
    let configured_camera = &machine.configured_cameras()[0];
    assert_eq!(configured_camera.configured_id(), "C2");
    assert_eq!(configured_camera.configured_name(), "Bottom");
    assert_eq!(configured_camera.configured_looking(), Looking::Up);
    assert_eq!(configured_camera.configured_width(), 0);
    assert_eq!(configured_camera.configured_height(), 0);
    drop(cameras);
    let head = machine.head_mut("H1").unwrap();
    let top = head.camera_mut("C1").unwrap();
    assert_eq!(top.name(), "Top");
    assert_eq!(top.looking(), Looking::Down);
    assert_eq!(top.configured_looking(), Looking::Down);
    assert_eq!(top.width(), 640);
    assert_eq!(top.height(), 480);
    assert_eq!(top.configured_width(), 640);
    assert_eq!(top.configured_height(), 480);
    assert!(top.configured_class_name().is_some());

    assert_eq!(machine.actuators().len(), 1);
    assert_eq!(machine.configured_actuators().len(), 1);
    assert_eq!(machine.configured_actuators()[0].configured_id(), "AL2");
    assert_eq!(
        machine.configured_actuators()[0].configured_name(),
        "LIGHT_BOTTOM"
    );
    assert_eq!(
        machine.configured_actuators()[0].configured_driver_id(),
        None
    );
    assert_eq!(machine.cameras().len(), 1);
    assert_eq!(
        machine.feeders().len(),
        configuration.machine_configuration().feeder_ids().count()
    );
    assert_eq!(
        machine.configured_feeders().len(),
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
    let configured_feeder = machine
        .configured_feeders()
        .iter()
        .find(|feeder| feeder.configured_id() == "f0805-1k")
        .unwrap();
    assert_eq!(configured_feeder.configured_name(), "f0805-1k");
    assert_eq!(configured_feeder.configured_part_id(), Some("R0805-1K"));
    assert!(configured_feeder.configured_enabled());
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
    let configured_axis = &machine.configured_axes()[0];
    assert_eq!(configured_axis.configured_id(), "motor");
    assert_eq!(configured_axis.configured_axis_type(), AxisType::Z);
    assert_eq!(configured_axis.configured_coordinate(), 0.0);
    assert!(configured_axis.configured_class_name().is_some());
    assert!(
        configured_axis
            .configured_letter()
            .is_none_or(|letter| !letter.is_empty())
    );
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

#[test]
fn job_run_carries_the_configuration_backed_spi_machine() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let configuration = Configuration::load(&directory).unwrap();
    let job = load_job(directory.join("pnp-test-panelized.job.xml")).unwrap();

    let run = JobRun::new(&job, configuration.machine_configuration()).unwrap();
    let machine = run.configured_machine();
    assert_eq!(machine.configured_id(), "machine");
    assert_eq!(
        machine.configured_class_name(),
        Some("org.openpnp.machine.reference.ReferenceMachine")
    );
    assert_eq!(machine.configured_heads().len(), 1);
    assert_eq!(machine.configured_heads()[0].configured_id(), "H1");
    assert_eq!(
        machine.configured_feeders().len(),
        configuration.machine_configuration().feeder_ids().count()
    );
    assert_eq!(machine.configured_cameras().len(), 1);

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let preview_directory = tempfile::tempdir().unwrap();
    for file in ["parts.xml", "packages.xml"] {
        fs::copy(
            root.join("src/main/resources/config").join(file),
            preview_directory.path().join(file),
        )
        .unwrap();
    }
    fs::copy(
        root.join("src/test/resources/config/SampleJobTest/machine.xml"),
        preview_directory.path().join("machine.xml"),
    )
    .unwrap();
    let preview_job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();
    let preview = JobRun::preview(
        &preview_job,
        preview_directory.path(),
        600.0,
        PreviewOptions::default(),
    )
    .unwrap();
    let expected_configuration = Configuration::load(preview_directory.path()).unwrap();
    assert_eq!(
        preview.configured_machine().configured_feeders().len(),
        expected_configuration
            .machine_configuration()
            .feeder_ids()
            .count()
    );
    assert!(!preview.configured_machine().configured_heads().is_empty());
    assert!(
        preview
            .configured_machine()
            .configured_class_name()
            .is_some()
    );
}
