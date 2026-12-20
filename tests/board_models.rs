use std::path::PathBuf;

use openpnp::{
    geometry::Side,
    model::{
        Board, ErrorHandling, Fiducial, HolderKind, Identifiable, Length, LengthUnit, Named, Panel,
        PlacementType,
    },
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/test/resources/config/JobProcessorTest")
        .join(name)
}

#[test]
fn loads_the_legacy_board_fixture_and_normalizes_placements() {
    let board = Board::load(fixture("pnp-test.board.xml")).unwrap();
    assert_eq!(board.name(), "pnp-test.board.xml");
    assert_eq!(board.id(), "pnp-test.board.xml");
    assert_eq!(board.dimensions.units(), Some(LengthUnit::Millimeters));
    assert_eq!((board.dimensions.x(), board.dimensions.y()), (37.0, 28.5));
    assert_eq!(board.placements.len(), 24);
    assert_eq!(board.fiducials().count(), 0);

    let first = board.placement("R1").unwrap();
    assert_eq!(first.id(), "R1");
    assert_eq!(first.part_id.as_deref(), Some("R0805-1K"));
    assert_eq!(first.placement_type, PlacementType::Placement);
    assert_eq!(first.side, Side::Top);
    assert!(first.enabled);
    assert_eq!(first.rank, 0);
    assert_eq!(
        first.location.to_pose().unwrap(),
        openpnp::geometry::Pose {
            x_mm: 31.0,
            y_mm: 6.0,
            z_mm: 0.0,
            rotation_deg: 0.0,
        }
    );
    let bottom = board.placement("R24").unwrap();
    assert_eq!(bottom.side, Side::Bottom);
    assert_eq!(bottom.location.rotation(), 45.0);
}

#[test]
fn parses_fiducials_comments_error_handling_and_units() {
    let board = Board::from_xml(
        r#"<openpnp-board name="custom" version="1.1">
            <dimensions units="Inches" x="1" y="2"/>
            <fiducials>
                <placement id="F1" side="Bottom" part-id="FID" type="Fiducial"
                           enabled="false" rank="2">
                    <location units="Millimeters" x="10" y="20" z="0.5" rotation="90"/>
                    <comments>panel mark</comments>
                    <error-handling>Defer</error-handling>
                </placement>
            </fiducials>
            <placements>
                <placement id="OLD-PLACE" type="Place"/>
                <placement id="OLD-IGNORE" type="Ignore"/>
            </placements>
        </openpnp-board>"#,
    )
    .unwrap();
    assert_eq!(board.version, Some(1.1));
    assert_eq!((board.dimensions.x(), board.dimensions.y()), (1.0, 2.0));
    assert_eq!(board.dimensions.units(), Some(LengthUnit::Inches));
    assert_eq!(
        board.dimensions.to_pose().unwrap().x_mm,
        25.4,
        "units stay attached to the model"
    );
    assert_eq!(board.placements.len(), 3);
    let fiducial = board.placement("F1").unwrap();
    assert_eq!(fiducial.placement_type, PlacementType::Fiducial);
    assert!(fiducial.is_fiducial());
    assert!(!fiducial.enabled);
    assert_eq!(fiducial.rank, 2);
    assert_eq!(fiducial.side, Side::Bottom);
    assert_eq!(fiducial.error_handling, ErrorHandling::Defer);
    assert_eq!(fiducial.comments.as_deref(), Some("panel mark"));
    let mark: &dyn Fiducial = fiducial;
    assert_eq!(mark.location(), fiducial.location);
    assert_eq!(board.fiducials().count(), 1);

    let legacy_place = board.placement("OLD-PLACE").unwrap();
    assert_eq!(legacy_place.placement_type, PlacementType::Placement);
    assert!(legacy_place.enabled);
    let legacy_ignore = board.placement("OLD-IGNORE").unwrap();
    assert_eq!(legacy_ignore.placement_type, PlacementType::Placement);
    assert!(!legacy_ignore.enabled);
}

#[test]
fn board_rejects_malformed_or_duplicate_placements() {
    let bad_rank = Board::from_xml(
        r#"<openpnp-board><placements><placement id="R1" rank="x"/></placements></openpnp-board>"#,
    );
    assert!(
        format!("{:#}", bad_rank.unwrap_err()).contains("invalid rank"),
        "rank errors must name the field"
    );

    let bad_units = Board::from_xml(
        r#"<openpnp-board><dimensions units="Parsecs" x="1" y="1"/></openpnp-board>"#,
    );
    assert!(bad_units.is_err());

    let duplicate = Board::from_xml(
        r#"<openpnp-board><placements>
            <placement id="R1"/>
            <placement id="R1"/>
        </placements></openpnp-board>"#,
    );
    assert!(
        format!("{:#}", duplicate.unwrap_err()).contains("ambiguous"),
        "duplicate placement errors must name the conflict"
    );
}

#[test]
fn loads_the_panel_fixture_with_child_board_locations() {
    let panel = Panel::load(fixture("pnp-test.panel.xml")).unwrap();
    assert_eq!(panel.name(), "pnp-test.panel.xml");
    assert_eq!(panel.version, Some(2.0));
    assert_eq!(
        (panel.dimensions.x(), panel.dimensions.y()),
        (71.016, 64.336)
    );
    assert_eq!(panel.children.len(), 3);
    assert_eq!(panel.placements.len(), 0);
    let first = panel.child("Brd1").unwrap();
    assert_eq!(first.kind, HolderKind::Board);
    assert_eq!(first.file_name, "pnp-test.board.xml");
    assert_eq!(first.side, Side::Top);
    assert!(!first.check_fiducials);
    assert!(first.locally_enabled);
    assert_eq!((first.location.x(), first.location.y()), (3.0, 3.25));
    let bottom = panel.child("Brd3").unwrap();
    assert_eq!(bottom.side, Side::Bottom);
    assert_eq!(bottom.location.rotation(), -90.0);
}

#[test]
fn parses_panel_children_placements_pseudo_ids_and_legacy_fields() {
    let panel = Panel::from_xml(
        r#"<openpnp-panel name="array" version="2.0">
            <id>PnlOld</id>
            <columns>2</columns>
            <rows>1</rows>
            <x-gap units="Millimeters" value="3"/>
            <y-gap units="Mils" value="100"/>
            <part-id>FID</part-id>
            <check-fids>true</check-fids>
            <dimensions units="Millimeters" x="80" y="40"/>
            <fiducials>
                <placement id="PF1" type="Fiducial"><location units="Millimeters" x="1" y="2"/></placement>
            </fiducials>
            <children>
                <object class="org.openpnp.model.BoardLocation" side="Bottom" id="B1"
                        file-name="board.xml" check-fiducials="true" locally-enabled="false">
                    <location units="Inches" x="1" y="2" z="-0.25" rotation="15"/>
                </object>
                <object class="org.openpnp.model.PanelLocation" id="P1"
                        panel-file="sub.panel.xml" enabled="true">
                    <location units="Millimeters" x="5" y="6"/>
                </object>
                <board-location id="B2" board-file="legacy.xml" side="Top" enabled="false">
                    <location units="Millimeters" x="7" y="8"/>
                    <placed><entry><string>A1</string><boolean>true</boolean></entry></placed>
                </board-location>
            </children>
            <pseudo-placement-ids>
                <string>B1⇒PF1</string>
                <string>B2⇒PF1</string>
            </pseudo-placement-ids>
        </openpnp-panel>"#,
    )
    .unwrap();
    assert_eq!(panel.name(), "array");
    assert_eq!(panel.legacy_id.as_deref(), Some("PnlOld"));
    assert_eq!(panel.legacy_columns, Some(2));
    assert_eq!(panel.legacy_rows, Some(1));
    assert_eq!(panel.x_gap, Some(Length::new(3.0, LengthUnit::Millimeters)));
    assert_eq!(panel.y_gap, Some(Length::new(100.0, LengthUnit::Mils)));
    assert_eq!(panel.legacy_part_id.as_deref(), Some("FID"));
    assert_eq!(panel.check_fids, Some(true));
    assert_eq!(panel.fiducials().count(), 1);
    assert_eq!(panel.pseudo_placement_ids, ["B1⇒PF1", "B2⇒PF1"]);

    assert_eq!(panel.children.len(), 3);
    let board = panel.child("B1").unwrap();
    assert_eq!(board.kind, HolderKind::Board);
    assert!(!board.locally_enabled);
    assert!(board.check_fiducials);
    assert_eq!(board.location.units(), Some(LengthUnit::Inches));
    assert_eq!(board.location.rotation(), 15.0);
    assert_eq!(
        board.location.to_pose().unwrap().x_mm,
        25.4,
        "child locations keep their saved units"
    );

    let sub = panel.child("P1").unwrap();
    assert_eq!(sub.kind, HolderKind::Panel);
    assert_eq!(sub.file_name, "sub.panel.xml");
    assert_eq!(sub.side, Side::Top);
    assert!(sub.locally_enabled);

    let legacy = panel.child("B2").unwrap();
    assert_eq!(legacy.file_name, "legacy.xml");
    assert!(!legacy.locally_enabled);
    assert_eq!(legacy.placed.get("A1"), Some(&true));
}

#[test]
fn panel_rejects_duplicate_children_and_unknown_objects() {
    let duplicate = Panel::from_xml(
        r#"<openpnp-panel><children>
            <board-location id="B1" board-file="a.xml"/>
            <board-location id="B1" board-file="b.xml"/>
        </children></openpnp-panel>"#,
    );
    assert!(
        format!("{:#}", duplicate.unwrap_err()).contains("duplicate"),
        "duplicate child errors must name the conflict"
    );
    let unknown = Panel::from_xml(
        r#"<openpnp-panel><children>
            <object class="example.Unknown" id="X1" file-name="x.xml"/>
        </children></openpnp-panel>"#,
    );
    assert!(
        format!("{:#}", unknown.unwrap_err()).contains("unsupported"),
        "unknown child classes must be rejected"
    );
    let missing_id = Panel::from_xml(
        r#"<openpnp-panel><children>
            <object class="org.openpnp.model.BoardLocation" file-name="x.xml"/>
        </children></openpnp-panel>"#,
    );
    assert!(missing_id.is_err());
}
