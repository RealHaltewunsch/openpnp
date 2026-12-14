use std::{fs, path::Path};

use openpnp::{
    gcode::GcodeConfiguration,
    job::load_job,
    machine::MachineConfiguration,
    motion::Kinematics,
    routes::preview_routes,
    simulation::{Operation, simulate},
};

#[test]
fn previews_pick_and_place_waypoints_for_the_reference_job() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path();
    for file in ["parts.xml", "packages.xml"] {
        fs::copy(
            root.join("src/main/resources/config").join(file),
            config.join(file),
        )
        .unwrap();
    }
    fs::copy(
        root.join("src/test/resources/config/SampleJobTest/machine.xml"),
        config.join("machine.xml"),
    )
    .unwrap();

    let job = load_job(root.join("samples/pnp-test/pnp-test.job.xml")).unwrap();
    let machine = MachineConfiguration::load(config).unwrap();
    let model = Kinematics::load(config.join("machine.xml")).unwrap();
    let gcode = GcodeConfiguration::load(config.join("machine.xml")).unwrap();
    let simulation = simulate(&job, &machine).unwrap();
    let routes = preview_routes(&simulation, &machine, &model, Some((&gcode, 600.0))).unwrap();

    assert_eq!(simulation.placements, 32);
    assert_eq!(routes.len(), 64);
    assert_eq!(routes[0].approach.nozzle_pose.z_mm, 0.0);
    assert_eq!(routes[0].contact.nozzle_pose.z_mm, -10.0);
    assert_eq!(routes[0].retract.nozzle_pose.z_mm, 0.0);
    assert_eq!(
        routes[0].contact.driver_commands[0].commands[0],
        "G1 X140.2221 Y90.5336 Z-10.0000 C4.8651 F600.00"
    );
    let place = &routes[1];
    let Operation::Place { nominal_pose, .. } = simulation.operations[place.operation_index] else {
        panic!("missing paired placement");
    };
    assert!(place.contact.nozzle_pose.z_mm > nominal_pose.z_mm);
}
