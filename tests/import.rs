use std::io::Cursor;

use openpnp::{
    geometry::Side,
    import::{BottomX, PartIds, altium_csv, kicad_csv, kicad_pos, write_board},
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
