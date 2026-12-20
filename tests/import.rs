use std::io::Cursor;

use openpnp::{
    geometry::Side,
    import::{
        BottomX, PartIds, altium_csv, diptrace_csv, kicad_csv, kicad_pos, proteus_pkp, write_board,
    },
};

#[test]
fn imports_the_repository_kicad_and_altium_samples() {
    let kicad = kicad_pos(
        Cursor::new(include_str!("../samples/kicad-example-F.Cu.pos")),
        BottomX::Mirrored,
    )
    .unwrap();
    let altium = altium_csv(include_bytes!("../samples/altium-example.csv").as_slice()).unwrap();

    assert_eq!(kicad[0].reference, "C1");
    assert_eq!(kicad[0].pose.x_mm, 128.905);
    assert_eq!(kicad[0].side, Side::Top);
    assert_eq!(altium[0].reference, "C1");
    assert_eq!(altium[0].pose.y_mm, 7.2263);
    assert_eq!(altium[0].footprint, "NICHICON_A");
}

#[test]
fn converts_bottom_coordinates_and_writes_escaped_board_xml() {
    let input = "Ref,Val,Package,PosX,PosY,Rot,Side\nU1,\"A&B <C>\",SOIC,-1,0.5,45,bottom\n";
    let rows = kicad_csv(input.as_bytes(), true, BottomX::Mirrored).unwrap();
    let mut output = Vec::new();
    write_board(
        &mut output,
        "Test \"board\"",
        [40.0, 20.0],
        &rows,
        PartIds::FootprintAndValue,
    )
    .unwrap();

    let output = String::from_utf8(output).unwrap();
    let board = roxmltree::Document::parse(&output).unwrap();
    let placement = board
        .descendants()
        .find(|node| node.has_tag_name("placement"))
        .unwrap();
    let pose = placement
        .children()
        .find(|node| node.has_tag_name("location"))
        .unwrap();
    assert_eq!(placement.attribute("part-id"), Some("SOIC-A&B <C>"));
    assert_eq!(placement.attribute("side"), Some("Bottom"));
    assert_eq!(pose.attribute("x"), Some("25.4"));
    assert_eq!(pose.attribute("y"), Some("12.7"));
    assert_eq!(pose.attribute("rotation"), Some("135"));
}

#[test]
fn imports_diptrace_rows_with_sides_and_rotation() {
    let input = "RefDes,Name,X (mm),Y (mm),Side,Rotate,Value\n\
                 C1,C0603,8.6,7.2,Top,0,1nF\n\
                 U2,QFP-44,10.81,22.99,Bottom,180,0.1uF/16V\n";
    let rows = diptrace_csv(Cursor::new(input)).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].reference, "C1");
    assert_eq!(rows[0].footprint, "C0603");
    assert_eq!(rows[0].value, "1nF");
    assert_eq!(rows[0].side, Side::Top);
    assert_eq!(rows[0].pose.x_mm, 8.6);
    assert_eq!(rows[0].pose.y_mm, 7.2);
    assert_eq!(rows[0].pose.z_mm, 0.0);
    assert_eq!(rows[0].pose.rotation_deg, 0.0);
    assert_eq!(rows[1].reference, "U2");
    assert_eq!(rows[1].side, Side::Bottom);
    assert_eq!(rows[1].pose.rotation_deg, 180.0);
    assert_eq!(rows[1].value, "0.1uF/16V");
}

#[test]
fn rejects_malformed_diptrace_rows_with_line_context() {
    let error =
        diptrace_csv(Cursor::new("header\nC1,C0603,not-a-number,7.2,Top,0,1nF\n")).unwrap_err();
    assert!(format!("{error:#}").contains("DipTrace line 2"));

    let error = diptrace_csv(Cursor::new("header\nC1,C0603,1,2,Top,0\n")).unwrap_err();
    assert!(format!("{error:#}").contains("DipTrace line 2"));
    assert!(format!("{error:#}").contains("needs 7 columns"));
}

#[test]
fn imports_proteus_rows_with_layers_rotation_and_quotes() {
    let input = "\"R1\",\"10k\",\"0402\",TOP,270,15.1678,15.24\n\
                 \"R11\",\"22\",\"0402\",BOTTOM,-180,2.6416,11.5062\n";
    let rows = proteus_pkp(Cursor::new(input), false).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].reference, "R1");
    assert_eq!(rows[0].value, "10k");
    assert_eq!(rows[0].footprint, "0402");
    assert_eq!(rows[0].side, Side::Top);
    assert_eq!(rows[0].pose.x_mm, 15.1678);
    assert_eq!(rows[0].pose.y_mm, 15.24);
    assert_eq!(rows[0].pose.rotation_deg, 270.0);
    assert_eq!(rows[1].reference, "R11");
    assert_eq!(rows[1].side, Side::Bottom);
    assert_eq!(rows[1].pose.rotation_deg, -180.0);
}

#[test]
fn proteus_units_and_stock_code_columns_are_honored() {
    let thou = "Title\nUnits: thou\n\"R1\",\"10k\",\"0402\",TOP,90,1000,500\n";
    let rows = proteus_pkp(Cursor::new(thou), false).unwrap();
    assert_eq!(rows.len(), 1);
    assert!((rows[0].pose.x_mm - 25.4).abs() < 1e-12);
    assert!((rows[0].pose.y_mm - 12.7).abs() < 1e-12);
    assert_eq!(rows[0].pose.rotation_deg, 90.0);

    let stock = "\"R1\",\"10k\",\"0402\",\"ST-77\",TOP,90,1.5,2.5\n";
    let rows = proteus_pkp(Cursor::new(stock), true).unwrap();
    assert_eq!(rows[0].reference, "R1");
    assert_eq!(rows[0].footprint, "0402");
    assert_eq!(rows[0].pose.x_mm, 1.5);
    assert_eq!(rows[0].pose.y_mm, 2.5);
    assert_eq!(rows[0].pose.rotation_deg, 90.0);
    assert!(proteus_pkp(Cursor::new(stock), false).is_err());
}

#[test]
fn rejects_malformed_proteus_rows_with_line_context() {
    let error = proteus_pkp(
        Cursor::new("header\n\"R1\",\"10k\",\"0402\",TOP,90,1.5\n"),
        false,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("Proteus line 2"));
    assert!(format!("{error:#}").contains("needs 7 columns"));

    let error = proteus_pkp(
        Cursor::new("\"R1\",\"10k\",\"0402\",TOP,not-angle,1.5,2.5\n"),
        false,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("Proteus line 1"));
    assert!(format!("{error:#}").contains("invalid rotation"));
}
