use std::path::{Path, PathBuf};

use openpnp::{
    geometry::Side,
    model::{ErrorHandling, HolderKind, Job, JobErrorHandling, Length, LengthUnit},
};

fn repository_file(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

#[test]
fn parses_modern_job_root_panel_and_all_state_maps() {
    let job = Job::from_xml(
        r#"<openpnp-job version="2.0">
            <root-panel version="2.0">
                <dimensions units="Millimeters" x="80" y="40"/>
                <placements>
                    <placement id="P1" side="Top" part-id="R1"/>
                </placements>
                <children>
                    <object class="org.openpnp.model.BoardLocation" id="Brd1" side="Top"
                            file-name="b.xml" locally-enabled="true">
                        <location units="Millimeters" x="10" y="20"/>
                    </object>
                    <object class="org.openpnp.model.PanelLocation" id="Pnl1" side="Bottom"
                            file-name="p.xml" locally-enabled="false" check-fiducials="true">
                        <location units="Millimeters" x="30" y="40" z="-5" rotation="90"/>
                    </object>
                </children>
                <pseudo-placement-ids>
                    <string>Brd1⇒P1</string>
                </pseudo-placement-ids>
            </root-panel>
            <placed-status-map>
                <entry><string>Brd1⇒R1</string><boolean>true</boolean></entry>
            </placed-status-map>
            <enabled-state-map>
                <entry><string>Brd1⇒R1</string><boolean>false</boolean></entry>
            </enabled-state-map>
            <check-fiducials-state-map>
                <entry><string>Brd1</string><boolean>true</boolean></entry>
            </check-fiducials-state-map>
            <error-handling-state-map>
                <entry><string>Brd1⇒R1</string><error-handling>Defer</error-handling></entry>
            </error-handling-state-map>
            <error-handling>Defer</error-handling>
        </openpnp-job>"#,
    )
    .unwrap();
    assert_eq!(job.version, Some(2.0));
    assert!(!job.is_legacy_layout());
    assert!(job.legacy_panels.is_empty());
    assert!(job.legacy_board_locations.is_empty());
    let panel = job.root_panel.as_ref().unwrap();
    assert_eq!((panel.dimensions.x(), panel.dimensions.y()), (80.0, 40.0));
    assert_eq!(panel.placements.len(), 1);
    assert_eq!(panel.pseudo_placement_ids, ["Brd1⇒P1"]);
    assert_eq!(panel.children.len(), 2);
    let board = &panel.children[0];
    assert_eq!(board.kind, HolderKind::Board);
    assert_eq!(board.id, "Brd1");
    assert_eq!(board.file_name, "b.xml");
    assert_eq!(board.side, Side::Top);
    assert!(board.locally_enabled);
    assert_eq!((board.location.x(), board.location.y()), (10.0, 20.0));
    let sub_panel = &panel.children[1];
    assert_eq!(sub_panel.kind, HolderKind::Panel);
    assert_eq!(sub_panel.side, Side::Bottom);
    assert!(!sub_panel.locally_enabled);
    assert!(sub_panel.check_fiducials);
    assert_eq!(sub_panel.location.rotation(), 90.0);
    assert_eq!(sub_panel.location.z(), -5.0);

    assert_eq!(job.placed_status_map.get("Brd1⇒R1"), Some(&true));
    assert_eq!(job.enabled_state_map.get("Brd1⇒R1"), Some(&false));
    assert_eq!(job.check_fiducials_state_map.get("Brd1"), Some(&true));
    assert_eq!(
        job.error_handling_state_map.get("Brd1⇒R1"),
        Some(&ErrorHandling::Defer)
    );
    assert_eq!(job.error_handling, JobErrorHandling::Defer);
    assert!(job.retrieve_placed_status("Brd1", "R1"));
    assert!(!job.retrieve_placed_status("Brd1", "missing"));
    assert!(!job.retrieve_enabled_state("Brd1", Some("R1"), true));
    assert!(job.retrieve_enabled_state("Brd1", None, true));
    assert!(job.retrieve_check_fiducials_state("Brd1", false));
    assert_eq!(
        job.retrieve_error_handling_state("Brd1", "R1", ErrorHandling::Default),
        ErrorHandling::Defer
    );
    assert_eq!(
        job.retrieve_error_handling_state("Brd1", "missing", ErrorHandling::Alert),
        ErrorHandling::Alert
    );
}

#[test]
fn parses_legacy_array_panel_and_board_locations() {
    let job = Job::load(repository_file("tests/fixtures/legacy-array.job.xml")).unwrap();
    assert_eq!(job.version, None);
    assert!(job.is_legacy_layout());
    assert!(job.root_panel.is_none());
    assert_eq!(job.legacy_panels.len(), 1);
    let panel = job.legacy_array_panel().unwrap();
    assert_eq!(panel.legacy_id.as_deref(), Some("Array"));
    assert_eq!(panel.legacy_columns, Some(2));
    assert_eq!(panel.legacy_rows, Some(1));
    assert_eq!(panel.x_gap, Some(Length::new(3.0, LengthUnit::Millimeters)));
    assert_eq!(panel.y_gap, Some(Length::new(2.0, LengthUnit::Millimeters)));
    assert_eq!(panel.check_fids, Some(false));

    assert_eq!(job.legacy_board_locations.len(), 2);
    let first = &job.legacy_board_locations[0];
    assert_eq!(first.kind, HolderKind::Board);
    assert_eq!(first.id, "");
    assert_eq!(
        first.file_name,
        "../../src/test/resources/config/JobProcessorTest/pnp-test.board.xml"
    );
    assert_eq!(first.side, Side::Bottom);
    assert!(first.locally_enabled);
    assert!(!first.check_fiducials);
    assert_eq!(first.placed.get("R13"), Some(&true));
    assert_eq!(first.location.units(), Some(LengthUnit::Millimeters));
    assert_eq!(
        (
            first.location.x(),
            first.location.y(),
            first.location.z(),
            first.location.rotation()
        ),
        (10.0, 20.0, -5.0, 15.0)
    );
    let second = &job.legacy_board_locations[1];
    assert!(!second.locally_enabled);
    assert!(second.placed.is_empty());
    assert_eq!(job.error_handling, JobErrorHandling::Alert);
    assert!(job.placed_status_map.is_empty());
}

#[test]
fn parses_flat_legacy_board_locations_without_array_panel() {
    let job = Job::load(repository_file("samples/EAT001/EAT001.job.xml")).unwrap();
    assert!(job.legacy_panels.is_empty());
    assert_eq!(job.legacy_board_locations.len(), 1);
    let location = &job.legacy_board_locations[0];
    assert_eq!(location.kind, HolderKind::Board);
    assert_eq!(location.id, "");
    assert_eq!(location.file_name, "EAT001.board.xml");
    assert_eq!(location.side, Side::Top);
    assert!(location.locally_enabled);
    assert_eq!(
        (location.location.x(), location.location.y()),
        (122.12319220708015, 18.302962757388883)
    );
}

#[test]
fn state_helpers_store_retrieve_and_remove_values() {
    let mut job = Job::from_xml("<openpnp-job/>").unwrap();
    assert_eq!(job.version, None);
    assert_eq!(job.error_handling, JobErrorHandling::Alert);
    job.store_placed_status("Brd1", "R1", true);
    assert!(job.retrieve_placed_status("Brd1", "R1"));
    job.remove_placed_status("Brd1", "R1");
    assert!(!job.retrieve_placed_status("Brd1", "R1"));

    job.store_enabled_state("Brd1", None, false);
    job.store_enabled_state("Brd1", Some("R1"), false);
    assert!(!job.retrieve_enabled_state("Brd1", None, true));
    assert!(!job.retrieve_enabled_state("Brd1", Some("R1"), true));
    job.remove_enabled_state("Brd1", Some("R1"));
    assert!(job.retrieve_enabled_state("Brd1", Some("R1"), true));
    job.remove_all_enabled_state();
    assert!(job.retrieve_enabled_state("Brd1", None, true));

    job.store_check_fiducials_state("Brd1", true);
    assert!(job.retrieve_check_fiducials_state("Brd1", false));
    job.remove_check_fiducials_state("Brd1");
    assert!(!job.retrieve_check_fiducials_state("Brd1", false));
    job.store_check_fiducials_state("Brd1", true);
    job.remove_all_check_fiducials_state();
    assert!(!job.retrieve_check_fiducials_state("Brd1", false));

    job.store_error_handling_state("Brd1", "R1", ErrorHandling::Alert);
    assert_eq!(
        job.retrieve_error_handling_state("Brd1", "R1", ErrorHandling::Default),
        ErrorHandling::Alert
    );
    job.remove_error_handling_state("Brd1", "R1");
    assert_eq!(
        job.retrieve_error_handling_state("Brd1", "R1", ErrorHandling::Default),
        ErrorHandling::Default
    );
    job.store_error_handling_state("Brd1", "R1", ErrorHandling::Defer);
    job.remove_all_error_handling_state();
    assert!(job.error_handling_state_map.is_empty());
}

#[test]
fn rejects_conflicting_legacy_layouts_and_malformed_job_fields() {
    let conflict = Job::from_xml(
        r#"<openpnp-job>
            <root-panel/>
            <board-locations>
                <board-location board-file="b.xml"/>
            </board-locations>
        </openpnp-job>"#,
    )
    .unwrap_err();
    assert!(format!("{conflict:#}").contains("both root-panel"));

    let conflict_array = Job::from_xml(
        r#"<openpnp-job>
            <root-panel/>
            <panels><panel/></panels>
        </openpnp-job>"#,
    )
    .unwrap_err();
    assert!(format!("{conflict_array:#}").contains("both root-panel"));

    let two_panels =
        Job::from_xml("<openpnp-job><panels><panel/><panel/></panels></openpnp-job>").unwrap_err();
    assert!(format!("{two_panels:#}").contains("legacy jobs support one array panel"));

    let bad_version = Job::from_xml("<openpnp-job version=\"two\"></openpnp-job>").unwrap_err();
    assert!(format!("{bad_version:#}").contains("invalid job version"));

    let duplicate_map = Job::from_xml(
        r#"<openpnp-job>
            <placed-status-map>
                <entry><string>Brd1⇒R1</string><boolean>true</boolean></entry>
                <entry><string>Brd1⇒R1</string><boolean>false</boolean></entry>
            </placed-status-map>
        </openpnp-job>"#,
    )
    .unwrap_err();
    assert!(format!("{duplicate_map:#}").contains("duplicate key"));

    let bad_job_error =
        Job::from_xml("<openpnp-job><error-handling>Ignore</error-handling></openpnp-job>")
            .unwrap_err();
    assert!(format!("{bad_job_error:#}").contains("invalid job error-handling"));

    let bad_map_value = Job::from_xml(
        r#"<openpnp-job>
            <error-handling-state-map>
                <entry><string>Brd1⇒R1</string><error-handling>Nope</error-handling></entry>
            </error-handling-state-map>
        </openpnp-job>"#,
    )
    .unwrap_err();
    assert!(format!("{bad_map_value:#}").contains("invalid error-handling"));

    let ambiguous_placement = Job::from_xml(
        r#"<openpnp-job><root-panel><placements>
            <placement id="Brd1⇒R1"/>
        </placements></root-panel></openpnp-job>"#,
    )
    .unwrap_err();
    assert!(format!("{ambiguous_placement:#}").contains("ambiguous placement ID"));

    let bad_pseudo = Job::from_xml(
        r#"<openpnp-job><root-panel><pseudo-placement-ids>
            <string>no-separator</string>
        </pseudo-placement-ids></root-panel></openpnp-job>"#,
    )
    .unwrap_err();
    assert!(format!("{bad_pseudo:#}").contains("invalid or duplicate pseudo-placement ID"));

    let missing_file = Job::from_xml(
        "<openpnp-job><board-locations><board-location side=\"Top\"/></board-locations></openpnp-job>",
    )
    .unwrap_err();
    assert!(format!("{missing_file:#}").contains("needs a file name"));
}
