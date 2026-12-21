use std::{cell::Cell, fs};

use openpnp::{
    geometry::{Pose, Side},
    job::{JobMount, MountKind, create_job, load_job},
    machine::MachineConfiguration,
    model::ErrorHandling,
    runtime::{JobRun, RunState},
    simulation::OwnedOperation,
};

/// Build a two-placement job on one feeder with configurable job and
/// placement error handling. Operations are Feed, Pick, Place, Feed, Pick,
/// Place when the nozzle already carries a compatible tip.
fn fixture(
    processor: Option<&str>,
    job_error_handling: &str,
    placement_error_handling: [Option<&str>; 2],
) -> (tempfile::TempDir, openpnp::job::JobPlan) {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path();
    let processor = match processor {
        Some(attrs) => format!(r#"<pnp-job-processor {attrs}/>"#),
        None => String::new(),
    };
    fs::write(
        config.join("machine.xml"),
        format!(
            r#"<openpnp-machine>
            <machine class="org.openpnp.machine.reference.ReferenceMachine">
                {processor}
                <heads>
                    <head class="org.openpnp.machine.reference.ReferenceHead" id="H">
                        <nozzles>
                            <nozzle class="org.openpnp.machine.reference.ReferenceNozzle" id="N" current-nozzle-tip-id="T">
                                <compatible-nozzle-tip-ids><string>T</string></compatible-nozzle-tip-ids>
                            </nozzle>
                        </nozzles>
                    </head>
                </heads>
                <drivers>
                    <driver class="org.openpnp.machine.reference.driver.GcodeDriver" id="D" units="Millimeters"/>
                </drivers>
                <feeders>
                    <feeder class="org.openpnp.machine.reference.feeder.ReferenceTubeFeeder" id="FA" enabled="true" part-id="A">
                        <location units="Millimeters" x="30" y="35" z="-3"/>
                    </feeder>
                </feeders>
                <nozzle-tips>
                    <nozzle-tip class="org.openpnp.machine.reference.ReferenceNozzleTip" id="T"/>
                </nozzle-tips>
            </machine>
        </openpnp-machine>"#
        ),
    )
    .unwrap();
    fs::write(
        config.join("parts.xml"),
        r#"<openpnp-parts>
            <part id="A" package-id="PK" height="2" height-units="Millimeters"/>
        </openpnp-parts>"#,
    )
    .unwrap();
    fs::write(
        config.join("packages.xml"),
        r#"<openpnp-packages>
            <package id="PK"><compatible-nozzle-tip-ids><string>T</string></compatible-nozzle-tip-ids></package>
        </openpnp-packages>"#,
    )
    .unwrap();
    let board = config.join("board.xml");
    let mut board_xml = String::from(
        r#"<openpnp-board name="B">
            <dimensions units="Millimeters" x="80" y="50"/>
            <placements>"#,
    );
    for (index, error_handling) in placement_error_handling.into_iter().enumerate() {
        let error = error_handling
            .map(|value| format!("<error-handling>{value}</error-handling>"))
            .unwrap_or_default();
        board_xml.push_str(&format!(
            r#"<placement id="P{index}" side="Top" part-id="A" type="Place" rank="{index}">
                {error}<location units="Millimeters" x="{}" y="10" rotation="0"/>
            </placement>"#,
            10.0 + index as f64 * 10.0
        ));
    }
    board_xml.push_str("</placements></openpnp-board>");
    fs::write(&board, board_xml).unwrap();
    let job_path = config.join("job.xml");
    create_job(
        &job_path,
        &[JobMount {
            id: "B".into(),
            source: board,
            kind: MountKind::Board,
            side: Side::Top,
            nominal_pose: Pose::default(),
            enabled: true,
            check_fiducials: false,
        }],
    )
    .unwrap();
    let xml = fs::read_to_string(&job_path).unwrap();
    assert!(xml.contains("</openpnp-job>"));
    fs::write(
        &job_path,
        xml.replacen(
            "</openpnp-job>",
            &format!("<error-handling>{job_error_handling}</error-handling></openpnp-job>"),
            1,
        ),
    )
    .unwrap();
    let plan = load_job(&job_path).unwrap();
    (directory, plan)
}

fn advance_to_first_place(run: &mut JobRun) {
    run.start().unwrap();
    while !matches!(
        run.operations()[run.completed_operations()],
        OwnedOperation::Place { .. }
    ) {
        run.step(|_| Ok(())).unwrap();
    }
}

#[test]
fn deferred_handling_retries_only_feeder_operations_with_override_precedence() {
    // Placement override Defer wins over the job default Alert.
    let (directory, job) = fixture(
        Some(r#"max-placement-retries="2" feeder-fault-limit="0""#),
        "Alert",
        [Some("Defer"), None],
    );
    assert_eq!(
        job.effective_error_handling("B", "P0"),
        ErrorHandling::Defer
    );
    assert_eq!(
        job.effective_error_handling("B", "P1"),
        ErrorHandling::Alert
    );
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    assert_eq!(run.completed_operations(), 2);

    let error = run
        .step(|_| Err(anyhow::anyhow!("place failed")))
        .unwrap_err();
    assert!(format!("{error:#}").contains("place failed"));
    assert_eq!(run.state(), RunState::Running);
    assert!(run.deferred_retry_pending());
    assert_eq!(run.completed_operations(), 2);
    assert_eq!(run.placement_processing_count("B", "P0"), 1);
    assert_eq!(run.feeder_faults("FA"), Some(vec![true]));
    assert!(!run.feeder_disabled("FA"));

    run.step(|_| Ok(())).unwrap();
    assert_eq!(run.placement_changes().len(), 1);
    assert!(!run.deferred_retry_pending());
    assert_eq!(run.feeder_faults("FA"), Some(vec![false, true]));
    while run.state() == RunState::Running {
        run.step(|_| Ok(())).unwrap();
    }
    assert_eq!(run.state(), RunState::Completed);
    assert_eq!(run.placement_changes().len(), 2);

    // Job-wide Defer applies to placements with Default handling.
    let (directory, job) = fixture(
        Some(r#"max-placement-retries="2" feeder-fault-limit="0""#),
        "Defer",
        [None, Some("Alert")],
    );
    assert_eq!(
        job.effective_error_handling("B", "P0"),
        ErrorHandling::Defer
    );
    assert_eq!(
        job.effective_error_handling("B", "P1"),
        ErrorHandling::Alert
    );
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    run.step(|_| Err(anyhow::anyhow!("first failure")))
        .unwrap_err();
    assert_eq!(run.state(), RunState::Running);
    assert!(run.deferred_retry_pending());
    assert_eq!(run.placement_processing_count("B", "P0"), 1);
    run.step(|_| Err(anyhow::anyhow!("second failure")))
        .unwrap_err();
    assert_eq!(run.state(), RunState::Failed);
    assert!(!run.deferred_retry_pending());
    assert_eq!(run.placement_processing_count("B", "P0"), 2);

    // Placement Alert override wins over job-wide Defer and records no fault.
    let (directory, job) = fixture(
        Some(r#"max-placement-retries="3" feeder-fault-limit="0""#),
        "Defer",
        [Some("Alert"), None],
    );
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    run.step(|_| Err(anyhow::anyhow!("alert failure")))
        .unwrap_err();
    assert_eq!(run.state(), RunState::Failed);
    assert!(!run.deferred_retry_pending());
    assert_eq!(run.placement_processing_count("B", "P0"), 0);
    assert_eq!(run.feeder_faults("FA"), None);

    // Without a saved processor the job default is Alert and nothing retries.
    let (directory, job) = fixture(None, "Alert", [None, None]);
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    run.step(|_| Err(anyhow::anyhow!("default alert")))
        .unwrap_err();
    assert_eq!(run.state(), RunState::Failed);
    assert_eq!(run.feeder_faults("FA"), None);
}

#[test]
fn interrupting_error_stops_deferred_placement_without_recording_a_fault() {
    let (directory, job) = fixture(
        Some(r#"max-placement-retries="5" feeder-fault-limit="0""#),
        "Defer",
        [None, None],
    );
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    let error = run
        .step(|_| Err(openpnp::runtime::interrupting("operator stopped")))
        .unwrap_err();
    assert!(format!("{error:#}").contains("operator stopped"));
    assert_eq!(run.state(), RunState::Failed);
    assert!(!run.deferred_retry_pending());
    assert_eq!(run.completed_operations(), 2);
    assert_eq!(run.placement_processing_count("B", "P0"), 0);
    assert_eq!(run.feeder_faults("FA"), None);

    // Live cancellation errors also stop without recording a feeder fault.
    let (directory, job) = fixture(
        Some(r#"max-placement-retries="5" feeder-fault-limit="0""#),
        "Defer",
        [None, None],
    );
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    run.step(|_| Err(anyhow::anyhow!("job cancelled between controller actions")))
        .unwrap_err();
    assert_eq!(run.state(), RunState::Failed);
    assert!(!run.deferred_retry_pending());
    assert_eq!(run.placement_processing_count("B", "P0"), 0);
    assert_eq!(run.feeder_faults("FA"), None);
}

#[test]
fn deferred_retries_stop_at_max_placement_retries() {
    let (directory, job) = fixture(
        Some(r#"max-placement-retries="3" feeder-fault-limit="0""#),
        "Defer",
        [None, None],
    );
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    let calls = Cell::new(0);
    for expected in 1..=3 {
        let error = run
            .step(|_| {
                calls.set(calls.get() + 1);
                Err(anyhow::anyhow!("place failed"))
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("operation 3"));
        assert_eq!(run.completed_operations(), 2);
        assert_eq!(run.placement_processing_count("B", "P0"), expected);
        if expected < 3 {
            assert_eq!(run.state(), RunState::Running);
            assert!(run.deferred_retry_pending());
        } else {
            assert_eq!(run.state(), RunState::Failed);
            assert!(!run.deferred_retry_pending());
        }
    }
    assert_eq!(calls.get(), 3);
    assert_eq!(run.feeder_faults("FA"), Some(vec![true, true, true]));
    assert!(run.placement_changes().is_empty());
    assert!(run.step(|_| Ok(())).is_err());
}

#[test]
fn feeder_fault_window_rolls_off_and_limit_disables_feeder() {
    // A window of two keeps one success between faults from disabling the feeder.
    let (directory, job) = fixture(
        Some(r#"max-placement-retries="5" feeder-fault-limit="2" feeder-fault-window-size="2""#),
        "Defer",
        [None, None],
    );
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    run.start().unwrap();

    run.step(|_| Ok(())).unwrap(); // Feed P0
    run.step(|_| Err(anyhow::anyhow!("pick failed")))
        .unwrap_err(); // Pick P0 fails once
    assert_eq!(run.state(), RunState::Running);
    assert_eq!(run.feeder_faults("FA"), Some(vec![true]));
    run.step(|_| Ok(())).unwrap(); // Pick P0 succeeds
    run.step(|_| Ok(())).unwrap(); // Place P0 succeeds -> success recorded
    assert_eq!(run.feeder_faults("FA"), Some(vec![false, true]));
    assert!(!run.feeder_disabled("FA"));

    run.step(|_| Ok(())).unwrap(); // Feed P1
    run.step(|_| Err(anyhow::anyhow!("pick failed again")))
        .unwrap_err(); // Pick P1 fails; window of two holds one fault
    assert_eq!(run.state(), RunState::Running);
    assert_eq!(run.feeder_faults("FA"), Some(vec![true, false]));
    assert!(!run.feeder_disabled("FA"));
    assert_eq!(run.placement_processing_count("B", "P1"), 1);
    run.step(|_| Ok(())).unwrap(); // Pick P1 succeeds
    run.step(|_| Ok(())).unwrap(); // Place P1 succeeds
    assert_eq!(run.state(), RunState::Completed);
    assert!(!run.feeder_disabled("FA"));
    assert_eq!(run.feeder_faults("FA"), Some(vec![false, true]));

    // Two faults inside a larger window disable the feeder; the pending retry
    // is not executed because the feeder is now disabled.
    let (directory, job) = fixture(
        Some(r#"max-placement-retries="5" feeder-fault-limit="2" feeder-fault-window-size="6""#),
        "Defer",
        [None, None],
    );
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    run.step(|_| Err(anyhow::anyhow!("first place failure")))
        .unwrap_err();
    assert!(!run.feeder_disabled("FA"));
    assert!(run.deferred_retry_pending());
    run.step(|_| Err(anyhow::anyhow!("second place failure")))
        .unwrap_err();
    assert!(run.feeder_disabled("FA"));
    assert_eq!(run.feeder_faults("FA"), Some(vec![true, true]));
    assert_eq!(run.placement_processing_count("B", "P0"), 2);
    assert_eq!(run.state(), RunState::Running);
    assert!(run.deferred_retry_pending());

    let error = run
        .step(|_| panic!("a disabled feeder must not run"))
        .unwrap_err();
    assert!(format!("{error:#}").contains("disabled after reaching the feeder fault limit"));
    assert_eq!(run.state(), RunState::Failed);
    assert!(!run.deferred_retry_pending());
    assert_eq!(run.completed_operations(), 2);
}

#[test]
fn pause_steps_through_logical_feed_before_next_motion() {
    // Default stepping-to-next-motion=true lets a non-moving Feed complete,
    // then pauses before the next Pick motion.
    let (directory, job) = fixture(None, "Alert", [None, None]);
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    assert!(matches!(run.operations()[0], OwnedOperation::Feed { .. }));
    assert!(matches!(run.operations()[1], OwnedOperation::Pick { .. }));
    run.start().unwrap();
    run.request_pause().unwrap();
    assert_eq!(run.state(), RunState::Running);
    run.step(|operation| {
        assert!(matches!(operation, OwnedOperation::Feed { .. }));
        Ok(())
    })
    .unwrap();
    assert_eq!(run.state(), RunState::Paused);
    assert_eq!(run.completed_operations(), 1);
    assert!(run.step(|_| panic!("paused before Pick motion")).is_err());

    // A pause request when the next operation already moves pauses at once.
    run.start().unwrap();
    run.request_pause().unwrap();
    assert_eq!(run.state(), RunState::Paused);
    assert!(run.step(|_| panic!("paused before Pick motion")).is_err());

    // With stepping-to-next-motion=false the pause applies before Feed.
    let (directory, job) = fixture(
        Some(r#"stepping-to-next-motion="false""#),
        "Alert",
        [None, None],
    );
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    run.start().unwrap();
    run.request_pause().unwrap();
    assert_eq!(run.state(), RunState::Paused);
    assert_eq!(run.completed_operations(), 0);
    assert!(run.step(|_| panic!("paused before Feed")).is_err());

    // The saved flag is exposed unchanged on the run.
    assert!(!run.job_processor().stepping_to_next_motion);
}

#[test]
fn deferred_retry_snapshot_tracks_structured_pending_state() {
    let (directory, job) = fixture(
        Some(r#"max-placement-retries="3" feeder-fault-limit="2" feeder-fault-window-size="4""#),
        "Defer",
        [None, None],
    );
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    assert!(run.deferred_retry_snapshot().is_none());
    advance_to_first_place(&mut run);

    run.step(|_| Err(anyhow::anyhow!("first failure")))
        .unwrap_err();
    let snapshot = run.deferred_retry_snapshot().expect("pending snapshot");
    assert_eq!(snapshot.operation_index, 2);
    assert_eq!(snapshot.feeder_id, "FA");
    assert_eq!(snapshot.board_id, "B");
    assert_eq!(snapshot.placement_id, "P0");
    assert_eq!(snapshot.placement_processing_count, 1);
    assert_eq!(snapshot.max_placement_retries, 3);
    assert_eq!(snapshot.feeder_fault_limit, 2);
    assert_eq!(snapshot.feeder_fault_window_size, 4);
    assert_eq!(snapshot.feeder_faults, vec![true]);
    assert!(!snapshot.feeder_disabled);

    run.step(|_| Err(anyhow::anyhow!("second failure")))
        .unwrap_err();
    let snapshot = run.deferred_retry_snapshot().expect("pending snapshot");
    assert_eq!(snapshot.placement_processing_count, 2);
    assert_eq!(snapshot.feeder_faults, vec![true, true]);
    assert!(snapshot.feeder_disabled);
    assert!(run.deferred_retry_pending());
    assert_eq!(run.state(), RunState::Running);

    let error = run
        .step(|_| panic!("disabled feeder must not run"))
        .unwrap_err();
    assert!(format!("{error:#}").contains("disabled after reaching the feeder fault limit"));
    assert!(run.deferred_retry_snapshot().is_none());
}

#[test]
fn reconciliation_latch_blocks_retry_and_restart_until_acknowledged() {
    let (directory, job) = fixture(Some(r#"max-placement-retries="3""#), "Defer", [None, None]);
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    run.step(|_| Err(anyhow::anyhow!("place failed")))
        .unwrap_err();
    assert!(run.deferred_retry_pending());

    run.require_reconciliation();
    assert!(run.reconciliation_required());
    let error = run
        .step(|_| panic!("reconciliation latch must block retry"))
        .unwrap_err();
    assert!(format!("{error:#}").contains("requires machine reconciliation"));
    assert!(run.deferred_retry_pending());
    assert!(run.deferred_retry_snapshot().is_some());

    run.pause().unwrap();
    let error = run.start().unwrap_err();
    assert!(format!("{error:#}").contains("requires machine reconciliation"));
    assert_eq!(run.state(), RunState::Paused);

    run.acknowledge_reconciliation();
    assert!(!run.reconciliation_required());
    run.start().unwrap();
    run.step(|_| Ok(())).unwrap();
    assert_eq!(run.placement_processing_count("B", "P0"), 1);
    assert_eq!(run.placement_changes().len(), 1);
    assert!(!run.deferred_retry_pending());
    assert!(run.deferred_retry_snapshot().is_none());
}

#[test]
fn interrupting_context_and_cancellation_never_record_deferred_state() {
    let (directory, job) = fixture(Some(r#"max-placement-retries="3""#), "Defer", [None, None]);
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    let error = run
        .step(|_| {
            Err(openpnp::runtime::interrupting(
                "live tray state update failed after controller actions: xml changed",
            )
            .context("operation failed"))
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("tray state update failed"));
    assert_eq!(run.state(), RunState::Failed);
    assert!(!run.deferred_retry_pending());
    assert!(run.deferred_retry_snapshot().is_none());
    assert_eq!(run.feeder_faults("FA"), None);
    assert_eq!(run.placement_processing_count("B", "P0"), 0);

    let (directory, job) = fixture(Some(r#"max-placement-retries="3""#), "Defer", [None, None]);
    let config = MachineConfiguration::load(directory.path()).unwrap();
    let mut run = JobRun::new(&job, &config).unwrap();
    advance_to_first_place(&mut run);
    let error = run
        .step(|_| Err(anyhow::anyhow!("job canceled by operator").context("dispatch failed")))
        .unwrap_err();
    assert!(format!("{error:#}").contains("canceled by operator"));
    assert_eq!(run.state(), RunState::Failed);
    assert!(!run.deferred_retry_pending());
    assert!(run.deferred_retry_snapshot().is_none());
    assert_eq!(run.feeder_faults("FA"), None);
    assert_eq!(run.placement_processing_count("B", "P0"), 0);
}
