use std::fs;
use std::path::Path;

use openpnp::configuration::Configuration;
use openpnp::machine::initialize_config_directory;
use openpnp::model::Named;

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
fn loads_catalog_records_and_placement_holder_references() {
    let directory = tempfile::tempdir().unwrap();
    write_required(directory.path());
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    for name in ["pnp-test.board.xml", "pnp-test.panel.xml"] {
        fs::copy(source.join(name), directory.path().join(name)).unwrap();
    }
    fs::write(
        directory.path().join("boards.xml"),
        "<openpnp-boards><board>pnp-test.board.xml</board></openpnp-boards>",
    )
    .unwrap();
    fs::write(
        directory.path().join("panels.xml"),
        "<openpnp-panels><panel>pnp-test.panel.xml</panel></openpnp-panels>",
    )
    .unwrap();
    fs::write(
        directory.path().join("vision-settings.xml"),
        r#"<openpnp-vision-settings>
            <visionSettings class="org.openpnp.model.BottomVisionSettings" id="BVS_Default" name="Default Bottom" enabled="true">
                <cv-pipeline/>
            </visionSettings>
            <vision-settings class="org.openpnp.model.FiducialVisionSettings" id="FVS_Default" enabled="false"/>
        </openpnp-vision-settings>"#,
    )
    .unwrap();

    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(configuration.directory(), directory.path());
    assert!(configuration.warnings().is_empty());

    let boards = configuration.boards();
    assert_eq!(boards.len(), 1);
    assert_eq!(boards[0].reference, "pnp-test.board.xml");
    assert_eq!(boards[0].path, directory.path().join("pnp-test.board.xml"));
    assert_eq!(boards[0].name.as_deref(), Some("pnp-test.board.xml"));
    assert_eq!(boards[0].class_name, None);
    assert!(configuration.board("pnp-test.board.xml").is_some());
    let board = &boards[0].board;
    assert_eq!(board.name(), "pnp-test.board.xml");
    assert_eq!((board.dimensions.x(), board.dimensions.y()), (37.0, 28.5));
    assert_eq!(board.placements.len(), 24);
    assert_eq!(
        board.placement("R1").unwrap().part_id.as_deref(),
        Some("R0805-1K")
    );

    let panels = configuration.panels();
    assert_eq!(panels.len(), 1);
    assert_eq!(panels[0].reference, "pnp-test.panel.xml");
    assert_eq!(panels[0].name.as_deref(), Some("pnp-test.panel.xml"));
    assert!(configuration.panel("pnp-test.panel.xml").is_some());
    let panel = &panels[0].panel;
    assert_eq!(panel.name(), "pnp-test.panel.xml");
    assert_eq!(
        (panel.dimensions.x(), panel.dimensions.y()),
        (71.016, 64.336)
    );
    assert_eq!(panel.children.len(), 3);
    assert_eq!(panel.child("Brd1").unwrap().file_name, "pnp-test.board.xml");

    let settings = configuration.vision_settings();
    assert_eq!(settings.len(), 2);
    assert_eq!(settings[0].id, "BVS_Default");
    assert_eq!(settings[0].name.as_deref(), Some("Default Bottom"));
    assert!(settings[0].enabled);
    assert_eq!(
        settings[0].class_name.as_deref(),
        Some("org.openpnp.model.BottomVisionSettings")
    );
    assert_eq!(settings[1].id, "FVS_Default");
    assert!(!settings[1].enabled);
    assert_eq!(
        settings[1].class_name.as_deref(),
        Some("org.openpnp.model.FiducialVisionSettings")
    );
    assert!(configuration.vision_settings_by_id("bvs_default").is_some());
}

#[test]
fn missing_optional_catalogs_and_referenced_files_are_handled_like_java() {
    let starter = tempfile::tempdir().unwrap();
    let starter_directory = starter.path().join("config");
    initialize_config_directory(&starter_directory).unwrap();
    let configuration = Configuration::load(&starter_directory).unwrap();
    assert!(configuration.boards().is_empty());
    assert!(configuration.panels().is_empty());
    assert!(configuration.vision_settings().is_empty());
    assert!(configuration.warnings().is_empty());

    let directory = tempfile::tempdir().unwrap();
    write_required(directory.path());
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    fs::copy(
        source.join("pnp-test.board.xml"),
        directory.path().join("pnp-test.board.xml"),
    )
    .unwrap();
    fs::write(
        directory.path().join("boards.xml"),
        r#"<openpnp-boards>
            <board>missing.board.xml</board>
            <board>pnp-test.board.xml</board>
            <board>pnp-test.board.xml</board>
            <board>broken.board.xml</board>
        </openpnp-boards>"#,
    )
    .unwrap();
    fs::write(directory.path().join("broken.board.xml"), "<not-a-board/>").unwrap();
    fs::write(
        directory.path().join("panels.xml"),
        "<openpnp-panels><panel>missing.panel.xml</panel></openpnp-panels>",
    )
    .unwrap();

    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(configuration.boards().len(), 1);
    assert_eq!(configuration.boards()[0].board.placements.len(), 24);
    assert_eq!(configuration.panels().len(), 0);
    assert_eq!(configuration.warnings().len(), 3);
    assert!(configuration.warnings().iter().any(|warning| {
        warning.contains("missing.board.xml") && warning.contains("file is missing")
    }));
    assert!(configuration.warnings().iter().any(|warning| {
        warning.contains("broken.board.xml") && warning.contains("file may be corrupt")
    }));
    assert!(configuration.warnings().iter().any(|warning| {
        warning.contains("missing.panel.xml") && warning.contains("file is missing")
    }));
}

#[test]
fn rejects_malformed_catalogs_and_duplicate_vision_ids() {
    let directory = tempfile::tempdir().unwrap();
    write_required(directory.path());
    fs::write(
        directory.path().join("boards.xml"),
        "<wrong-root><board>pnp-test.board.xml</board></wrong-root>",
    )
    .unwrap();
    let error = Configuration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("boards.xml"));

    fs::write(
        directory.path().join("boards.xml"),
        "<openpnp-boards></openpnp-boards>",
    )
    .unwrap();
    fs::write(
        directory.path().join("panels.xml"),
        "<openpnp-panels><panel> </panel></openpnp-panels>",
    )
    .unwrap();
    let error = Configuration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("panel entry requires a file path"));

    fs::remove_file(directory.path().join("panels.xml")).unwrap();
    fs::write(
        directory.path().join("vision-settings.xml"),
        r#"<openpnp-vision-settings>
            <visionSettings class="org.openpnp.model.BottomVisionSettings" id="BVS_Default" enabled="true"/>
            <visionSettings class="org.openpnp.model.BottomVisionSettings" id="bvs_default" enabled="false"/>
        </openpnp-vision-settings>"#,
    )
    .unwrap();
    let error = Configuration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate vision settings ID"));
}

#[test]
fn exposes_machine_catalogs_through_the_central_configuration() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let configuration = Configuration::load(&directory).unwrap();
    assert_eq!(
        configuration.machine_xml_path(),
        directory.join("machine.xml")
    );
    let part = configuration.part("R0805-1K").unwrap();
    assert_eq!(part.package_id, "R0805");
    assert_eq!(part.height_mm, Some(1.0));
    assert!(configuration.part("missing").is_none());
    assert!(configuration.parts().contains_key("R0805-1K"));

    assert!(configuration.packages().contains_key("R0805"));
    assert!(configuration.package_tips("R0805").unwrap().contains("NT3"));
    assert!(configuration.package_tips("missing").is_none());

    assert_eq!(configuration.nozzles().len(), 2);
    assert_eq!(configuration.nozzle("N1").unwrap().id, "N1");
    assert!(configuration.nozzle("missing").is_none());
    assert!(
        configuration
            .feeder_ids()
            .any(|(part_id, feeder_id)| part_id == "R0805-1K" && feeder_id == "f0805-1k")
    );
    assert_eq!(
        configuration
            .machine_configuration()
            .part("R0805-1K")
            .unwrap()
            .height_mm,
        Some(1.0)
    );
}

#[test]
fn parses_part_and_package_details_with_legacy_units_and_pads() {
    use openpnp::model::LengthUnit;

    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test/resources/config/JobProcessorTest");
    let configuration = Configuration::load(&fixtures).unwrap();
    let package = configuration.package("R0805").unwrap();
    assert_eq!(package.description.as_deref(), Some("R0805"));
    assert_eq!(package.footprint.units, LengthUnit::Millimeters);
    assert_eq!(package.footprint.pads.len(), 2);
    assert_eq!(package.footprint.pads[0].name, "1");
    assert_eq!(package.footprint.pads[0].x, -0.825);
    assert_eq!(package.footprint.pads[0].height, 1.25);
    assert!(configuration.packages_catalog().contains_key("R0805"));

    let directory = tempfile::tempdir().unwrap();
    write_required(directory.path());
    fs::write(
        directory.path().join("parts.xml"),
        r#"<openpnp-parts>
            <part id="R-0805-10K" name="" height-units="Inches" height="0.0325"
                  through-board-depth-units="Microns" through-board-depth="250"
                  package-id="0805" speed="2.0" pick-retry-count="4"/>
        </openpnp-parts>"#,
    )
    .unwrap();
    fs::write(
        directory.path().join("packages.xml"),
        r#"<openpnp-packages>
            <package id="0805" description="0805" tape-specification="8mm">
                <footprint units="Millimeters" body-width="2.0" body-height="1.25">
                    <pad name="1" x="-0.8" y="0" width="0.35" height="1.25" mark="true"/>
                    <pad name="2" x="0.8" y="0" width="0.35" height="1.25"/>
                </footprint>
                <compatible-nozzle-tip-ids class="java.util.ArrayList">
                    <string>NT1</string>
                    <string>NT2</string>
                </compatible-nozzle-tip-ids>
            </package>
        </openpnp-packages>"#,
    )
    .unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    let part = configuration.part("R-0805-10K").unwrap();
    assert_eq!(part.height.units(), Some(LengthUnit::Inches));
    assert!((part.height_mm.unwrap() - 0.8255).abs() < 1e-12);
    assert_eq!(part.speed, 2.0);
    assert_eq!(part.pick_retry_count, 4);
    let safe_z = part
        .height_for_safe_z()
        .unwrap()
        .convert_to_units(LengthUnit::Millimeters)
        .unwrap();
    assert!((safe_z.value() - 1.0755).abs() < 1e-12);
    assert_eq!(part.through_board_depth.units(), Some(LengthUnit::Microns));
    let package = configuration.package("0805").unwrap();
    assert_eq!(package.tape_specification.as_deref(), Some("8mm"));
    assert_eq!(package.footprint.body_width, 2.0);
    assert!(package.footprint.pads[0].mark);
    assert!(!package.footprint.pads[1].mark);
    assert!(package.compatible_nozzle_tip_set().contains("NT2"));

    fs::write(
        directory.path().join("packages.xml"),
        r#"<openpnp-packages><package id="bad"><footprint><pad x="1"/></footprint></package></openpnp-packages>"#,
    )
    .unwrap();
    let error = Configuration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("requires name"));

    fs::write(
        directory.path().join("packages.xml"),
        "<openpnp-packages></openpnp-packages>",
    )
    .unwrap();
    fs::write(
        directory.path().join("parts.xml"),
        r#"<openpnp-parts>
            <part id="same" height="1" package-id="p"/>
            <part id="same" height="2" package-id="p"/>
        </openpnp-parts>"#,
    )
    .unwrap();
    let error = Configuration::load(directory.path()).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate part ID"));
}

#[test]
fn exposes_full_models_with_legacy_class_and_panel_fields() {
    let directory = tempfile::tempdir().unwrap();
    write_required(directory.path());
    fs::write(
        directory.path().join("legacy.board.xml"),
        r#"<openpnp-board class="org.openpnp.model.Board" name="Legacy Board" version="1.0">
            <dimensions units="Millimeters" x="40" y="30"/>
            <fiducials>
                <fiducial id="F1" type="Fiducial"><location units="Millimeters" x="1" y="2"/></fiducial>
            </fiducials>
            <placements>
                <placement id="R1" part-id="P1" type="Place" enabled="false"/>
                <placement id="R2" type="Ignore"/>
            </placements>
        </openpnp-board>"#,
    )
    .unwrap();
    fs::write(
        directory.path().join("legacy.panel.xml"),
        r#"<openpnp-panel class="org.openpnp.model.Panel" name="Legacy Panel" version="2.0">
            <id>PnlOld</id>
            <columns>2</columns>
            <rows>1</rows>
            <x-gap units="Millimeters" value="3"/>
            <y-gap units="Millimeters" value="4"/>
            <dimensions units="Millimeters" x="83" y="34"/>
            <children>
                <object class="org.openpnp.model.BoardLocation" id="B1" side="Top" file-name="legacy.board.xml">
                    <location units="Millimeters" x="1" y="2"/>
                </object>
            </children>
        </openpnp-panel>"#,
    )
    .unwrap();
    fs::write(
        directory.path().join("boards.xml"),
        "<openpnp-boards><board>legacy.board.xml</board></openpnp-boards>",
    )
    .unwrap();
    fs::write(
        directory.path().join("panels.xml"),
        "<openpnp-panels><panel>legacy.panel.xml</panel></openpnp-panels>",
    )
    .unwrap();

    let configuration = Configuration::load(directory.path()).unwrap();
    let board_ref = &configuration.boards()[0];
    assert_eq!(board_ref.name.as_deref(), Some("Legacy Board"));
    assert_eq!(
        board_ref.class_name.as_deref(),
        Some("org.openpnp.model.Board")
    );
    let board = &board_ref.board;
    assert_eq!(board.class_name.as_deref(), Some("org.openpnp.model.Board"));
    assert_eq!(board.version, Some(1.0));
    assert_eq!(board.placements.len(), 3);
    assert_eq!(board.fiducials().count(), 1);
    assert!(!board.placement("R1").unwrap().enabled);
    assert!(!board.placement("R2").unwrap().enabled);

    let panel_ref = &configuration.panels()[0];
    assert_eq!(panel_ref.name.as_deref(), Some("Legacy Panel"));
    assert_eq!(
        panel_ref.class_name.as_deref(),
        Some("org.openpnp.model.Panel")
    );
    let panel = &panel_ref.panel;
    assert_eq!(panel.legacy_id.as_deref(), Some("PnlOld"));
    assert_eq!(panel.legacy_columns, Some(2));
    assert_eq!(panel.legacy_rows, Some(1));
    assert_eq!(panel.children.len(), 1);
    assert_eq!(panel.child("B1").unwrap().file_name, "legacy.board.xml");
}
