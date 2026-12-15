use std::path::Path;

use openpnp::{
    job::load_job,
    machine::MachineConfiguration,
    simulation::{Operation, simulate},
};

#[test]
fn simulates_all_placements_in_the_reference_machine_fixture() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let job = load_job(directory.join("pnp-test-panelized.job.xml")).unwrap();
    let config = MachineConfiguration::load(directory).unwrap();
    let result = simulate(&job, &config).unwrap();

    assert_eq!(result.placements, 96);
    assert_eq!(result.tip_changes, 2);
    assert_eq!(result.operations.len(), 290);
    assert!(matches!(
        result.operations[..4],
        [
            Operation::LoadTip {
                nozzle_id: "N1",
                tip_id: "NT3"
            },
            Operation::Feed {
                feeder_id: "f0805-1k",
                part_id: "R0805-1K",
                ..
            },
            Operation::Pick {
                nozzle_id: "N1",
                ..
            },
            Operation::Place {
                board_id: "Brd7",
                placement_id: "R13",
                ..
            }
        ]
    ));
}

#[test]
fn refuses_a_pending_placement_with_an_unknown_part() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let mut job = load_job(directory.join("pnp-test-panelized.job.xml")).unwrap();
    job.placements[0].part_id = Some("unconfigured-part".to_owned());
    let config = MachineConfiguration::load(directory).unwrap();

    let error = simulate(&job, &config).unwrap_err();
    assert_eq!(
        format!("{error:#}"),
        "placement R13 on Brd7: unknown part \"unconfigured-part\""
    );
}

#[test]
fn loaded_and_changeable_tips_must_be_available_on_the_default_head() {
    let directory = tempfile::tempdir().unwrap();
    let base = Path::new("src/main/resources/config");
    for name in ["packages.xml", "parts.xml"] {
        std::fs::copy(base.join(name), directory.path().join(name)).unwrap();
    }
    let job = load_job("samples/pnp-test/pnp-test.job.xml").unwrap();
    let original =
        std::fs::read_to_string("src/test/resources/config/SampleJobTest/machine.xml").unwrap();
    let mounted_elsewhere = original.replace("current-nozzle-tip-id=\"NT1\" changer-enabled=\"false\"", "changer-enabled=\"true\"")
        .replace("</heads>", r#"<head id="H2"><nozzles><nozzle id="N2" current-nozzle-tip-id="NT1"/></nozzles></head></heads>"#);
    let path = directory.path().join("machine.xml");
    for xml in [
        original.replace("<string>NT1</string>", ""),
        mounted_elsewhere,
    ] {
        std::fs::write(&path, xml).unwrap();
        let config = MachineConfiguration::load(directory.path()).unwrap();
        let error = simulate(&job, &config).unwrap_err();
        assert!(
            format!("{error:#}").contains("no available compatible nozzle tip"),
            "{error:#}"
        );
    }
    std::fs::write(
        &path,
        original.replace("</nozzle-tips>", "<nozzle-tip id=\"NT1\"/></nozzle-tips>"),
    )
    .unwrap();
    let error = MachineConfiguration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate nozzle tip ID"));
}
