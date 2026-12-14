use openpnp::{
    job::{JobPlan, load_job, update_placement_xml},
    machine::MachineConfiguration,
    runtime::{JobRun, RunState},
    simulation::{OwnedOperation, simulate},
};
use std::path::Path;

const JOB: &str = "src/test/resources/config/JobProcessorTest/pnp-test-panelized.job.xml";

fn fixture() -> (JobPlan, MachineConfiguration) {
    (
        load_job(JOB).unwrap(),
        MachineConfiguration::load(Path::new(JOB).parent().unwrap()).unwrap(),
    )
}

#[test]
fn runs_reference_job_across_pause_and_records_only_confirmed_places() {
    let (job, config) = fixture();
    let mut run = JobRun::new(&job, &config).unwrap();
    assert!(run.step(|_| panic!()).is_err());
    run.start().unwrap();
    for _ in 0..3 {
        run.step(|_| Ok(())).unwrap();
    }
    run.pause().unwrap();
    assert!(run.step(|_| panic!()).is_err());
    assert!(run.placement_changes().is_empty());
    run.start().unwrap();
    run.step(|op| {
        assert!(matches!(
            op,
            OwnedOperation::Place {
                placement_id,
                ..
            } if placement_id == "R13"
        ));
        Ok(())
    })
    .unwrap();
    assert_eq!(run.placement_changes().len(), 1);
    while run.state() == RunState::Running {
        run.step(|_| Ok(())).unwrap();
    }
    assert_eq!(run.state(), RunState::Completed);
    assert_eq!(run.completed_operations(), 290);
    assert_eq!(run.placement_changes().len(), 96);
    update_placement_xml(JOB, run.placement_changes()).unwrap();
    assert!(run.start().is_err());
}

#[test]
fn failed_place_is_not_recorded_or_retried() {
    let (job, config) = fixture();
    let mut run = JobRun::new(&job, &config).unwrap();
    run.start().unwrap();
    while run
        .step(|op| {
            if matches!(op, OwnedOperation::Place { .. }) {
                anyhow::bail!("missing confirmation");
            }
            Ok(())
        })
        .is_ok()
    {}
    assert_eq!(run.state(), RunState::Failed);
    assert_eq!(run.completed_operations(), 3);
    assert!(run.placement_changes().is_empty());
    assert!(run.start().is_err());
    assert!(run.step(|_| panic!()).is_err());
}

#[test]
fn abort_and_empty_job_are_terminal() {
    let (mut job, config) = fixture();
    let mut run = JobRun::new(&job, &config).unwrap();
    run.start().unwrap();
    run.pause().unwrap();
    run.abort().unwrap();
    assert_eq!(run.state(), RunState::Aborted);
    assert!(run.start().is_err());
    job.placements.clear();
    let mut empty = JobRun::new(&job, &config).unwrap();
    assert_eq!(empty.state(), RunState::Completed);
    assert!(empty.step(|_| panic!()).is_err());
}

#[test]
fn detached_steps_preserve_the_simulated_operations() {
    let (job, config) = fixture();
    let expected = serde_json::to_value(simulate(&job, &config).unwrap().operations).unwrap();
    let run = JobRun::new(&job, &config).unwrap();
    drop((job, config));
    assert_eq!(serde_json::to_value(run.operations()).unwrap(), expected);
}
