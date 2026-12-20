use std::fs;
use std::path::Path;

use openpnp::configuration::Configuration;

#[test]
fn exposes_legacy_machine_structure_from_the_central_configuration() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let configuration = Configuration::load(&directory).unwrap();
    let structure = configuration.machine_structure();

    assert_eq!(
        structure.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferenceMachine")
    );
    assert_eq!(structure.drivers.len(), 1);
    assert_eq!(
        structure.drivers[0].class_name.as_deref(),
        Some("org.openpnp.machine.reference.driver.NullDriver")
    );

    assert_eq!(structure.heads.len(), 1);
    let head = &structure.heads[0];
    assert_eq!(head.id.as_deref(), Some("H1"));
    assert_eq!(
        head.class_name.as_deref(),
        Some("org.openpnp.machine.reference.ReferenceHead")
    );
    assert_eq!(head.nozzles.len(), 2);
    assert_eq!(head.nozzles[0].id.as_deref(), Some("N1"));
    assert_eq!(head.nozzles[0].name.as_deref(), Some("N1"));
    assert!(head.nozzles[0].changer_enabled);
    assert!(head.nozzles[0].compatible_tips.contains(&"NT3".to_owned()));
    assert_eq!(head.actuators.len(), 3);
    assert!(head.actuators.iter().any(|actuator| {
        actuator.id.as_deref() == Some("AL1")
            && actuator.name.as_deref() == Some("LIGHT_TOP")
            && actuator.class_name.as_deref()
                == Some("org.openpnp.machine.reference.ReferenceActuator")
    }));
    assert_eq!(head.cameras.len(), 1);
    assert_eq!(head.cameras[0].id.as_deref(), Some("C1"));
    assert_eq!(head.cameras[0].name.as_deref(), Some("Top"));
    assert_eq!(head.cameras[0].looking.as_deref(), Some("Down"));
    assert_eq!(
        head.cameras[0].class_name.as_deref(),
        Some("org.openpnp.machine.reference.camera.ImageCamera")
    );

    assert_eq!(structure.cameras.len(), 1);
    assert_eq!(structure.cameras[0].id.as_deref(), Some("C2"));
    assert_eq!(structure.cameras[0].looking.as_deref(), Some("Up"));
    assert_eq!(
        structure.cameras[0].class_name.as_deref(),
        Some("org.openpnp.machine.reference.camera.SimulatedUpCamera")
    );
    assert_eq!(structure.actuators.len(), 1);
    assert_eq!(structure.actuators[0].id.as_deref(), Some("AL2"));
    assert_eq!(structure.actuators[0].name.as_deref(), Some("LIGHT_BOTTOM"));
}

#[test]
fn parses_axes_and_direct_driver_elements_tolerantly() {
    let directory = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cam-machine.xml");
    fs::copy(source, directory.path().join("machine.xml")).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main/resources/config/parts.xml"),
        directory.path().join("parts.xml"),
    )
    .unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main/resources/config/packages.xml"),
        directory.path().join("packages.xml"),
    )
    .unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    let structure = configuration.machine_structure();

    assert_eq!(structure.axes.len(), 3);
    assert_eq!(structure.axes[0].id.as_deref(), Some("motor"));
    assert_eq!(structure.axes[0].axis_type.as_deref(), Some("Z"));
    assert_eq!(structure.axes[0].letter.as_deref(), Some("Z"));
    assert_eq!(structure.axes[0].driver_id.as_deref(), Some("controller"));
    assert_eq!(structure.axes[1].input_axis_id.as_deref(), Some("motor"));
    assert_eq!(
        structure.axes[1].class_name.as_deref(),
        Some("org.openpnp.machine.reference.axis.ReferenceCamCounterClockwiseAxis")
    );
    assert_eq!(structure.heads.len(), 1);
    assert_eq!(structure.heads[0].id, None);
    assert_eq!(structure.heads[0].nozzles.len(), 2);
    assert_eq!(structure.heads[0].nozzles[0].id.as_deref(), Some("N1"));
    assert!(structure.heads[0].nozzles[0].compatible_tips.is_empty());
    assert!(structure.drivers.is_empty());
}
