use std::{fs, io::Cursor, process::Command};

use openpnp::{
    geometry::Side,
    import::{
        BottomX, PartIds, altium_csv, diptrace_csv, eagle_board, eagle_mountsmd_ulp, kicad_csv,
        kicad_pos, proteus_pkp, reference_csv, write_board,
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

#[test]
fn imports_reference_csv_with_quotes_semicolons_and_optional_columns() {
    let input = "# Designator;Val;Footprint;X (MM);Y (MM);Rotation;Side;HEIGHT(MIL);AddComment\n\
                 C1;\"10k, 1%\";\"0603\";\"10,5\";20;270;Bottom;10;\"note <x>\"\n\
                 FID1;1u;0603;1;2;-540;Top;0;\n";
    let rows = reference_csv(Cursor::new(input)).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].reference, "C1");
    assert_eq!(rows[0].value, "10k, 1%");
    assert_eq!(rows[0].footprint, "0603");
    assert_eq!(rows[0].side, Side::Bottom);
    assert!((rows[0].pose.x_mm - 10.5).abs() < 1e-12);
    assert_eq!(rows[0].pose.y_mm, 20.0);
    assert_eq!(rows[0].pose.rotation_deg, -90.0);
    assert!((rows[0].height_mm.unwrap() - 0.254).abs() < 1e-12);
    assert_eq!(rows[0].comments.as_deref(), Some("note <x>"));
    assert!(!rows[0].fiducial);

    assert_eq!(rows[1].reference, "FID1");
    assert_eq!(rows[1].side, Side::Top);
    assert_eq!(rows[1].pose.rotation_deg, -180.0);
    assert_eq!(rows[1].height_mm, Some(0.0));
    assert!(rows[1].fiducial);
}

#[test]
fn reference_csv_mil_headers_tabs_and_value_units_are_converted() {
    let mil = "Designator,Value,Footprint,Ref-X(MIL),Ref-Y(MIL),Rot,Layer\n\
               R1,\"10k\",0603,1000,500,180,Top\n";
    let rows = reference_csv(Cursor::new(mil)).unwrap();
    assert!((rows[0].pose.x_mm - 25.4).abs() < 1e-12);
    assert!((rows[0].pose.y_mm - 12.7).abs() < 1e-12);
    assert_eq!(rows[0].pose.rotation_deg, 180.0);
    assert_eq!(rows[0].side, Side::Top);
    assert_eq!(rows[0].height_mm, None);
    assert_eq!(rows[0].comments, None);

    let tab = "DESIGNATOR\tVAL\tFOOTPRINT\tX\tY\tROT\tSIDE\n\
               U1\tMCU\tQFP\t10.5mm\t2mil\t45\tY\n";
    let rows = reference_csv(Cursor::new(tab)).unwrap();
    assert_eq!(rows[0].pose.x_mm, 10.5);
    // Value suffixes are removed, but only a `(MIL)` header converts units.
    assert_eq!(rows[0].pose.y_mm, 2.0);
    assert_eq!(rows[0].pose.rotation_deg, 45.0);
    assert_eq!(rows[0].side, Side::Bottom);
}

#[test]
fn reference_csv_decodes_utf16_and_rejects_missing_headers_or_bad_rows() {
    let text = "Designator,Val,Footprint,X,Y,Rotation\nC1,1u,0603,1,2,0\n";
    let mut utf16 = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    let rows = reference_csv(Cursor::new(utf16)).unwrap();
    assert_eq!(rows[0].reference, "C1");

    let error = reference_csv(Cursor::new(
        "Designator,Val,Footprint,X,Y\nC1,1u,0603,1,2\n",
    ))
    .unwrap_err();
    assert!(format!("{error:#}").contains("unable to find relevant headers"));

    let error = reference_csv(Cursor::new(
        "Designator,Val,Footprint,X,Y,Rotation\nC1,1u,0603,bad,2,0\n",
    ))
    .unwrap_err();
    assert!(format!("{error:#}").contains("reference CSV line 2"));
    assert!(format!("{error:#}").contains("invalid X"));

    // Rows shorter than the widest recognized column are skipped like Java.
    let short = reference_csv(Cursor::new(
        "Designator,Val,Footprint,X,Y,Rotation\nC1,1u,0603,1,2\n",
    ))
    .unwrap();
    assert!(short.is_empty());
}

#[test]
fn writes_reference_csv_comments_fiducials_and_empty_value_part_ids() {
    let input = "Designator,Val,Footprint,X,Y,Rotation,AddComment\n\
                 FID1,1u,0603,1,2,0,\"first <mark>\"\n";
    let rows = reference_csv(Cursor::new(input)).unwrap();
    let mut output = Vec::new();
    write_board(
        &mut output,
        "Ref",
        [10.0, 10.0],
        &rows,
        PartIds::FootprintAndValue,
    )
    .unwrap();
    let output = String::from_utf8(output).unwrap();
    let document = roxmltree::Document::parse(&output).unwrap();
    let placement = document
        .descendants()
        .find(|node| node.has_tag_name("placement"))
        .unwrap();
    assert_eq!(placement.attribute("type"), Some("Fiducial"));
    assert_eq!(placement.attribute("part-id"), Some("0603-1u"));
    let comments = placement
        .children()
        .find(|node| node.has_tag_name("comments"))
        .unwrap();
    assert_eq!(comments.text(), Some("first <mark>"));

    let eagle = eagle_board(
        Cursor::new(
            r#"<eagle><drawing><board><elements>
                <element name="R1" library="rcl" package="R0805" value="" x="1" y="2"/>
            </elements></board></drawing></eagle>"#,
        ),
        false,
        None,
    )
    .unwrap();
    let mut output = Vec::new();
    write_board(
        &mut output,
        "Eagle",
        [10.0, 10.0],
        &eagle,
        PartIds::FootprintAndValue,
    )
    .unwrap();
    let output = String::from_utf8(output).unwrap();
    let document = roxmltree::Document::parse(&output).unwrap();
    let placement = document
        .descendants()
        .find(|node| node.has_tag_name("placement"))
        .unwrap();
    assert_eq!(placement.attribute("part-id"), Some("R0805"));
}

#[test]
fn imports_the_repository_eagle_board_sample() {
    let sample = include_str!("../src/test/resources/samples/eagle/eagle.brd");
    let rows = eagle_board(Cursor::new(sample), false, None).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].reference, "R1");
    assert_eq!(rows[0].footprint, "R0805");
    assert_eq!(rows[0].value, "");
    assert_eq!(rows[0].side, Side::Top);
    assert_eq!(rows[0].pose.x_mm, 7.62);
    assert_eq!(rows[0].pose.y_mm, 7.62);
    assert_eq!(rows[0].pose.rotation_deg, 0.0);
    assert_eq!(rows[0].height_mm, None);
    assert_eq!(rows[0].comments, None);
    assert!(!rows[0].fiducial);
}

#[test]
fn eagle_board_filters_sides_mirrors_rotation_and_adds_library_prefix() {
    let board = r#"<?xml version="1.0"?>
        <!DOCTYPE eagle SYSTEM "eagle.dtd">
        <eagle version="9.6.2"><drawing><board><elements>
            <element name="R1" library="rcl" package="R0805" value="10k" x="1.5" y="2.5"/>
            <element name="C2" library="rcl" package="C0603" value="100n" x="3" y="4" rot="MR90"/>
            <element name="U3" library="my lib" package="QFP" value="" x="5" y="6" rot="R270"/>
        </elements></board></drawing></eagle>"#;
    let rows = eagle_board(Cursor::new(board), false, None).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].footprint, "R0805");
    assert_eq!(rows[0].side, Side::Top);
    assert_eq!(rows[0].pose.rotation_deg, 0.0);
    assert_eq!(rows[1].reference, "C2");
    assert_eq!(rows[1].side, Side::Bottom);
    assert_eq!(rows[1].pose.rotation_deg, 90.0);
    assert_eq!(rows[2].pose.rotation_deg, 270.0);

    let prefixed = eagle_board(Cursor::new(board), true, None).unwrap();
    assert_eq!(prefixed[0].footprint, "rcl-R0805");
    assert_eq!(prefixed[1].footprint, "rcl-C0603");
    assert_eq!(prefixed[2].footprint, "my lib-QFP");

    let top = eagle_board(Cursor::new(board), false, Some(Side::Top)).unwrap();
    assert_eq!(top.len(), 2);
    assert!(top.iter().all(|row| row.side == Side::Top));
    let bottom = eagle_board(Cursor::new(board), false, Some(Side::Bottom)).unwrap();
    assert_eq!(bottom.len(), 1);
    assert_eq!(bottom[0].reference, "C2");
}

#[test]
fn eagle_board_handles_missing_packages_and_reports_malformed_input() {
    // A missing library/package definition still yields the placement, as Java does.
    let board = r#"<eagle><drawing><board><elements>
        <element name="R9" library="absent" package="MISSING" value="1k" x="1" y="2" rot="R45"/>
    </elements></board></drawing></eagle>"#;
    let rows = eagle_board(Cursor::new(board), false, None).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].footprint, "MISSING");
    assert_eq!(rows[0].pose.rotation_deg, 45.0);

    let empty = eagle_board(
        Cursor::new("<eagle><drawing><board><elements/></board></drawing></eagle>"),
        false,
        None,
    )
    .unwrap();
    assert!(empty.is_empty());

    let error = eagle_board(Cursor::new("<eagle><drawing>"), false, None).unwrap_err();
    assert!(format!("{error:#}").contains("parsing Eagle board XML"));
    let error = eagle_board(Cursor::new("<project/>"), false, None).unwrap_err();
    assert!(format!("{error:#}").contains("expected <eagle>"));
    let error = eagle_board(
        Cursor::new("<eagle><drawing><schematic/></drawing></eagle>"),
        false,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("has no <board>"));
    let error = eagle_board(
        Cursor::new(
            r#"<eagle><drawing><board><elements>
                <element name="R9" library="rcl" package="R0805" value="1k" x="bad" y="2"/>
            </elements></board></drawing></eagle>"#,
        ),
        false,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("Eagle element R9"));
    assert!(format!("{error:#}").contains("invalid x"));
}

#[test]
fn imports_the_repository_eagle_mountsmd_ulp_samples() {
    let demo_top = eagle_mountsmd_ulp(
        Cursor::new(include_str!("../samples/Demo Board/Demo Board v2.mnt")),
        Side::Top,
    )
    .unwrap();
    let demo_bottom = eagle_mountsmd_ulp(
        Cursor::new(include_str!("../samples/Demo Board/Demo Board v2.mnb")),
        Side::Bottom,
    )
    .unwrap();
    assert_eq!(demo_top.len(), 90);
    assert_eq!(demo_bottom.len(), 92);
    assert_eq!(demo_top[0].reference, "TOP_RULER_ORGIN");
    assert_eq!(demo_top[0].footprint, "RULER");
    assert_eq!(demo_top[0].side, Side::Top);
    assert_eq!(demo_top[1].reference, "C1");
    assert_eq!(demo_top[1].footprint, "ELECTRO-SMD-E-7.8MM");
    assert_eq!(demo_top[1].pose.x_mm, 48.11);
    assert_eq!(demo_top[1].pose.y_mm, 33.02);
    assert_eq!(demo_top[1].pose.rotation_deg, 90.0);
    assert_eq!(demo_bottom[1].reference, "FID-5");
    assert_eq!(demo_bottom[1].side, Side::Bottom);
    assert!(!demo_bottom[1].fiducial);

    let eat_top = eagle_mountsmd_ulp(
        Cursor::new(include_str!("../samples/EAT001/EAT001.mnt")),
        Side::Top,
    )
    .unwrap();
    let eat_bottom = eagle_mountsmd_ulp(
        Cursor::new(include_str!("../samples/EAT001/EAT001.mnb")),
        Side::Bottom,
    )
    .unwrap();
    assert_eq!(eat_top.len(), 16);
    assert_eq!(eat_bottom.len(), 15);
    // White-space fields keep Java's first-value/second-package split.
    assert_eq!(eat_top[0].reference, "C5");
    assert_eq!(eat_top[0].footprint, "16V");
    assert_eq!(eat_top[0].value, "0.1");

    let whole = eagle_mountsmd_ulp(
        Cursor::new(include_str!("../samples/test/mountsmd_whole_numbers.mnt")),
        Side::Top,
    )
    .unwrap();
    assert_eq!(whole.len(), 4);
    assert_eq!(whole[1].reference, "E$2");
    assert_eq!(whole[1].pose.x_mm, 33.02);
    assert_eq!(whole[1].pose.y_mm, 17.0);
    assert_eq!(whole[1].pose.rotation_deg, 90.0);
    assert_eq!(whole[1].footprint, "R1206");
    assert_eq!(whole[1].value, "");
}

#[test]
fn eagle_mountsmd_ulp_package_fallback_and_errors() {
    let input = "C1 1.5 2 90 0.1uF C0805\n\
                 R2 3 4 0 R0402\n\
                 R3 5 6 180 10k\n\
                 C5 23.70 23.50 180 0.1 16V 0805\n";
    let rows = eagle_mountsmd_ulp(Cursor::new(input), Side::Top).unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].footprint, "C0805");
    assert_eq!(rows[0].value, "0.1uF");
    // A missing package becomes the package, and the value is dropped.
    assert_eq!(rows[1].footprint, "R0402");
    assert_eq!(rows[1].value, "");
    assert_eq!(rows[2].footprint, "10k");
    assert_eq!(rows[2].value, "");
    // Extra value words after the package are ignored like Java's fields[4..5].
    assert_eq!(rows[3].footprint, "16V");
    assert_eq!(rows[3].value, "0.1");

    let error = eagle_mountsmd_ulp(Cursor::new("C1 1 2\n"), Side::Top).unwrap_err();
    assert!(format!("{error:#}").contains("Eagle mountsmd line 1 needs at least"));
    let error = eagle_mountsmd_ulp(Cursor::new("C1 1 2 0 value C0805\nR1 1 bad 0\n"), Side::Top)
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("Eagle mountsmd line 2 has invalid Y"),
        "unexpected error: {error:#}"
    );
    let error = eagle_mountsmd_ulp(Cursor::new("C1 NaN 2 0 value C0805\n"), Side::Top).unwrap_err();
    assert!(format!("{error:#}").contains("non-finite X"));
    let rows = eagle_mountsmd_ulp(Cursor::new("\nC1 1 2 0 value C0805\n"), Side::Bottom).unwrap();
    assert_eq!(rows[0].side, Side::Bottom);
}

#[test]
fn cli_imports_gerber_solder_paste_top_and_bottom_files() {
    let output = Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .args([
            "import",
            "samples/Demo Board/Demo Board v2.GTP",
            "--format",
            "gerber-solder-paste",
            "--name",
            "Demo Paste",
            "--bottom-input",
            "samples/Demo Board/Demo Board v2.GBP",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let board =
        openpnp::model::Board::from_xml(&String::from_utf8(output.stdout).unwrap()).unwrap();
    assert_eq!(board.name.as_deref(), Some("Demo Paste"));
    assert!(board.placements.is_empty());
    assert!(!board.solder_paste_pads.is_empty());
    assert!(
        board
            .solder_paste_pads
            .iter()
            .any(|pad| pad.side == Side::Top)
    );
    assert!(
        board
            .solder_paste_pads
            .iter()
            .any(|pad| pad.side == Side::Bottom)
    );
    assert!(board.solder_paste_pads.iter().all(|pad| {
        pad.name
            .as_deref()
            .is_some_and(|name| name.starts_with('D'))
    }));

    // A single .GBP input is imported on the bottom side.
    let bottom = Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .args([
            "import",
            "samples/Demo Board/Demo Board v2.GBP",
            "--format",
            "gerber-solder-paste",
            "--name",
            "Bottom Paste",
        ])
        .output()
        .unwrap();
    assert!(
        bottom.status.success(),
        "{}",
        String::from_utf8_lossy(&bottom.stderr)
    );
    let board =
        openpnp::model::Board::from_xml(&String::from_utf8(bottom.stdout).unwrap()).unwrap();
    assert!(!board.solder_paste_pads.is_empty());
    assert!(
        board
            .solder_paste_pads
            .iter()
            .all(|pad| pad.side == Side::Bottom)
    );
}

#[test]
fn cli_imports_a_kicad_footprint_as_package_xml() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("example.kicad_mod");
    fs::write(
        &path,
        "(module Example)\n\
         (pad \"1\" smd rect (at -1 2) (size 0.5 1) (layers F.Cu F.Paste F.Mask))\n\
         (pad 2 smd roundrect (at 1 -2 45) (size 1.2 0.8) (roundrect_rratio 0.25) (layers F.Cu))\n\
         (pad 3 thru_hole circle (at 0 0) (size 1 1) (layers *.Cu))\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_openpnp"))
        .args([
            "import-footprint",
            path.to_str().unwrap(),
            "--format",
            "kicad-mod",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    let document = roxmltree::Document::parse(&text).unwrap();
    let pads: Vec<_> = document
        .descendants()
        .filter(|node| node.has_tag_name("pad"))
        .collect();
    assert_eq!(pads.len(), 2);
    assert_eq!(pads[0].attribute("name"), Some("1"));
    assert_eq!(pads[0].attribute("y"), Some("-2"));
    assert_eq!(pads[1].attribute("name"), Some("2"));
    assert_eq!(pads[1].attribute("rotation"), Some("45"));
    assert_eq!(pads[1].attribute("roundness"), Some("25"));
}
