use std::fs;
use std::path::Path;

use openpnp::configuration::{
    Configuration, LocationEdit, PlacementEdit, PlacementHolderEdit, add_board_reference,
    add_board_reference_xml, add_panel_reference, remove_board_reference,
    remove_board_reference_xml, remove_panel_reference, update_board_file, update_board_xml,
    update_panel_xml, write_configuration_xml,
};
use openpnp::geometry::Side;
use openpnp::model::{Board, ErrorHandling, LengthUnit, Panel};

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/test/resources/config/JobProcessorTest")
        .join(name);
    fs::read_to_string(path).unwrap()
}

fn write_required(directory: &Path) {
    fs::write(
        directory.join("machine.xml"),
        "<openpnp-machine><machine></machine></openpnp-machine>",
    )
    .unwrap();
    fs::write(
        directory.join("parts.xml"),
        "<openpnp-parts></openpnp-parts>",
    )
    .unwrap();
    fs::write(
        directory.join("packages.xml"),
        "<openpnp-packages></openpnp-packages>",
    )
    .unwrap();
}

#[test]
fn edits_board_placements_losslessly_and_preserves_legacy_types() {
    let source = fixture("pnp-test.board.xml");
    let untouched = r#"      <placement version="1.1" id="R8" side="Top" part-id="R0201-10K" type="Place">
         <location units="Millimeters" x="6.0" y="22.0" z="0.0" rotation="0.0"/>
      </placement>"#;
    assert!(source.contains(untouched));

    let edit = PlacementHolderEdit {
        placements: vec![PlacementEdit {
            enabled: Some(false),
            part_id: Some(None),
            rank: Some(5),
            comments: Some(Some("do not place".to_owned())),
            error_handling: Some(ErrorHandling::Alert),
            location: Some(LocationEdit {
                x: Some(12.5),
                y: Some(7.25),
                rotation: Some(90.0),
                ..LocationEdit::default()
            }),
            ..PlacementEdit::new("R1", Side::Top)
        }],
        ..PlacementHolderEdit::default()
    };
    let updated = update_board_xml(&source, &edit).unwrap();
    assert!(
        updated.contains(untouched),
        "unrelated XML must stay intact"
    );
    assert!(
        updated.contains(r#"type="Place""#),
        "legacy type stays readable"
    );
    assert!(!updated.contains(r#"id="R1" side="Top" part-id"#));
    assert!(updated.contains(
        r#"<placement version="1.1" id="R2" side="Top" part-id="R0805-1K" type="Place">"#
    ));
    assert!(updated.contains("<comments>do not place</comments>"));
    assert!(updated.contains("<error-handling>Alert</error-handling>"));

    let board = Board::from_xml(&updated).unwrap();
    let placement = board.placement("R1").unwrap();
    assert!(!placement.enabled);
    assert_eq!(placement.part_id, None);
    assert_eq!(placement.rank, 5);
    assert_eq!(placement.comments.as_deref(), Some("do not place"));
    assert_eq!(placement.error_handling, ErrorHandling::Alert);
    assert_eq!(placement.location.x(), 12.5);
    assert_eq!(placement.location.y(), 7.25);
    assert_eq!(placement.location.rotation(), 90.0);
    assert_eq!(placement.location.units(), Some(LengthUnit::Millimeters));
    assert_eq!(board.placements.len(), 24);
}

#[test]
fn edits_legacy_fiducials_and_normalizes_ignore_when_enabled_changes() {
    let source = r#"<openpnp-board name="legacy">
   <dimensions units="Millimeters" x="40" y="30"/>
   <fiducials>
      <fiducial id="F1" type="Fiducial"/>
   </fiducials>
   <placements>
      <placement id="OLD-IGNORE" side="Top" type="Ignore"/>
   </placements>
</openpnp-board>"#;
    let edit = PlacementHolderEdit {
        placements: vec![
            PlacementEdit {
                comments: Some(Some("panel mark".to_owned())),
                location: Some(LocationEdit {
                    x: Some(1.0),
                    y: Some(2.0),
                    ..LocationEdit::default()
                }),
                ..PlacementEdit::new("F1", Side::Top)
            },
            PlacementEdit {
                enabled: Some(true),
                ..PlacementEdit::new("OLD-IGNORE", Side::Top)
            },
        ],
        ..PlacementHolderEdit::default()
    };
    let updated = update_board_xml(source, &edit).unwrap();
    assert!(updated.contains("<fiducial id=\"F1\" type=\"Fiducial\">"));
    assert!(
        updated
            .contains(r#"<placement enabled="true" id="OLD-IGNORE" side="Top" type="Placement"/>"#)
    );

    let board = Board::from_xml(&updated).unwrap();
    let fiducial = board.placement("F1").unwrap();
    assert!(fiducial.is_fiducial());
    assert_eq!(fiducial.comments.as_deref(), Some("panel mark"));
    assert_eq!(fiducial.location.x(), 1.0);
    let placement = board.placement("OLD-IGNORE").unwrap();
    assert!(placement.enabled);
    assert!(!placement.is_fiducial());
}

#[test]
fn edits_holder_name_dimensions_and_creates_missing_location() {
    let source = r#"<openpnp-board>
   <placements>
      <placement id="R1" side="Top"/>
   </placements>
</openpnp-board>"#;
    let edit = PlacementHolderEdit {
        name: Some(Some("new name".to_owned())),
        dimensions: Some(LocationEdit {
            units: Some(LengthUnit::Inches),
            x: Some(2.0),
            y: Some(1.5),
            ..LocationEdit::default()
        }),
        placements: vec![PlacementEdit {
            location: Some(LocationEdit {
                x: Some(3.0),
                y: Some(4.0),
                ..LocationEdit::default()
            }),
            ..PlacementEdit::new("R1", Side::Top)
        }],
    };
    let updated = update_board_xml(source, &edit).unwrap();
    let board = Board::from_xml(&updated).unwrap();
    assert_eq!(board.name.as_deref(), Some("new name"));
    assert_eq!(board.dimensions.units(), Some(LengthUnit::Inches));
    assert_eq!((board.dimensions.x(), board.dimensions.y()), (2.0, 1.5));
    let placement = board.placement("R1").unwrap();
    assert_eq!(placement.location.units(), Some(LengthUnit::Millimeters));
    assert_eq!((placement.location.x(), placement.location.y()), (3.0, 4.0));

    let clear = PlacementHolderEdit {
        name: Some(None),
        ..PlacementHolderEdit::default()
    };
    let cleared = update_board_xml(&updated, &clear).unwrap();
    assert_eq!(Board::from_xml(&cleared).unwrap().name, None);
}

#[test]
fn edits_panel_placements_and_keeps_children_unchanged() {
    let source = r#"<openpnp-panel name="panel" version="2.0">
   <dimensions units="Millimeters" x="80" y="40"/>
   <children>
      <object class="org.openpnp.model.BoardLocation" id="B1" side="Top" file-name="board.xml">
         <location units="Millimeters" x="1" y="2"/>
      </object>
   </children>
   <fiducials>
      <placement id="PF1" side="Top" type="Fiducial"/>
   </fiducials>
</openpnp-panel>"#;
    let child = r#"      <object class="org.openpnp.model.BoardLocation" id="B1" side="Top" file-name="board.xml">
         <location units="Millimeters" x="1" y="2"/>
      </object>"#;
    let edit = PlacementHolderEdit {
        placements: vec![PlacementEdit {
            part_id: Some(Some("FID".to_owned())),
            ..PlacementEdit::new("PF1", Side::Top)
        }],
        ..PlacementHolderEdit::default()
    };
    let updated = update_panel_xml(source, &edit).unwrap();
    assert!(updated.contains(child));
    let panel = Panel::from_xml(&updated).unwrap();
    assert_eq!(panel.children.len(), 1);
    let placement = panel.placements.iter().find(|p| p.id == "PF1").unwrap();
    assert_eq!(placement.part_id.as_deref(), Some("FID"));
    assert!(placement.is_fiducial());
}

#[test]
fn rejects_unknown_duplicate_and_malformed_edits() {
    let source = fixture("pnp-test.board.xml");
    let unknown = PlacementHolderEdit {
        placements: vec![PlacementEdit::new("MISSING", Side::Top)],
        ..PlacementHolderEdit::default()
    };
    let error = update_board_xml(&source, &unknown).unwrap_err();
    assert!(format!("{error:#}").contains("unknown placement"));

    let duplicate = PlacementHolderEdit {
        placements: vec![
            PlacementEdit::new("R1", Side::Top),
            PlacementEdit::new("R1", Side::Top),
        ],
        ..PlacementHolderEdit::default()
    };
    let error = update_board_xml(&source, &duplicate).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate placement selector"));

    let malformed = PlacementHolderEdit {
        placements: vec![PlacementEdit {
            location: Some(LocationEdit {
                x: Some(f64::NAN),
                ..LocationEdit::default()
            }),
            ..PlacementEdit::new("R1", Side::Top)
        }],
        ..PlacementHolderEdit::default()
    };
    let error = update_board_xml(&source, &malformed).unwrap_err();
    assert!(format!("{error:#}").contains("finite"));

    assert!(update_board_xml("<not-xml", &PlacementHolderEdit::default()).is_err());
    assert!(update_board_xml("<openpnp-panel/>", &PlacementHolderEdit::default()).is_err());
}

#[test]
fn edits_board_and_panel_catalogs_preserving_other_entries() {
    let boards =
        "<openpnp-boards>\n   <!-- keep -->\n   <board>a.board.xml</board>\n</openpnp-boards>\n";
    let added = add_board_reference_xml(boards, "b.board.xml").unwrap();
    assert!(added.contains("<!-- keep -->"));
    assert!(added.contains("   <board>a.board.xml</board>"));
    assert!(added.contains("   <board>b.board.xml</board>"));
    let error = add_board_reference_xml(&added, "b.board.xml").unwrap_err();
    assert!(format!("{error:#}").contains("duplicate board reference"));

    let removed = remove_board_reference_xml(&added, "a.board.xml").unwrap();
    assert!(removed.contains("<!-- keep -->"));
    assert!(!removed.contains("a.board.xml"));
    assert!(removed.contains("b.board.xml"));
    let error = remove_board_reference_xml(&removed, "missing.xml").unwrap_err();
    assert!(format!("{error:#}").contains("unknown board reference"));

    let self_closing = add_board_reference_xml("<openpnp-boards/>", "x.xml").unwrap();
    assert_eq!(
        self_closing,
        "<openpnp-boards><board>x.xml</board></openpnp-boards>"
    );
    let panels = add_board_reference_xml("<openpnp-panels/>", "x.xml");
    assert!(panels.is_err(), "wrong catalog root must be rejected");

    let panels = "<openpnp-panels>\n   <panel>a.panel.xml</panel>\n</openpnp-panels>\n";
    let added = openpnp::configuration::add_panel_reference_xml(panels, "b.panel.xml").unwrap();
    assert!(added.contains("b.panel.xml"));
    let removed =
        openpnp::configuration::remove_panel_reference_xml(&added, "a.panel.xml").unwrap();
    assert!(!removed.contains("a.panel.xml"));
}

#[test]
fn file_helpers_save_atomically_and_round_trip_through_configuration() {
    let directory = tempfile::tempdir().unwrap();
    write_required(directory.path());
    fs::write(
        directory.path().join("pnp-test.board.xml"),
        fixture("pnp-test.board.xml"),
    )
    .unwrap();
    fs::write(
        directory.path().join("pnp-test.panel.xml"),
        fixture("pnp-test.panel.xml"),
    )
    .unwrap();

    let edit = PlacementHolderEdit {
        placements: vec![PlacementEdit {
            enabled: Some(false),
            ..PlacementEdit::new("R1", Side::Top)
        }],
        ..PlacementHolderEdit::default()
    };
    let board_path = directory.path().join("pnp-test.board.xml");
    update_board_file(&board_path, &board_path, &edit).unwrap();
    assert!(
        !Board::load(&board_path)
            .unwrap()
            .placement("R1")
            .unwrap()
            .enabled
    );

    add_board_reference(directory.path().join("boards.xml"), "pnp-test.board.xml").unwrap();
    add_panel_reference(directory.path().join("panels.xml"), "pnp-test.panel.xml").unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    assert!(configuration.warnings().is_empty());
    assert_eq!(configuration.boards().len(), 1);
    assert_eq!(configuration.panels().len(), 1);
    assert!(
        !configuration.boards()[0]
            .board
            .placement("R1")
            .unwrap()
            .enabled
    );
    assert_eq!(configuration.panels()[0].panel.children.len(), 3);

    remove_board_reference(directory.path().join("boards.xml"), "pnp-test.board.xml").unwrap();
    remove_panel_reference(directory.path().join("panels.xml"), "pnp-test.panel.xml").unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    assert!(configuration.boards().is_empty());
    assert!(configuration.panels().is_empty());

    let missing = directory.path().join("missing.xml");
    let error = remove_board_reference(&missing, "x.xml").unwrap_err();
    assert!(format!("{error:#}").contains("does not exist"));
    assert!(write_configuration_xml(directory.path().join("bad.xml"), "<bad").is_err());
}
