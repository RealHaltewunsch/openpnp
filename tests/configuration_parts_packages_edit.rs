use std::fs;
use std::path::{Path, PathBuf};

use openpnp::configuration::{
    Configuration, PackageValues, PartValues, add_package, add_package_xml, add_part, add_part_xml,
    remove_package, remove_package_xml, remove_part, remove_part_xml, update_package,
    update_package_xml, update_part, update_part_xml,
};
use openpnp::model::{Length, LengthUnit};

fn fixture_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/test/resources/config")
        .join(name)
}

fn default_config_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main/resources/config")
}

fn copy_dir_files(source: &Path, target: &Path) {
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }
}

fn sample_part(id: &str) -> PartValues {
    PartValues {
        id: id.to_owned(),
        name: Some("Sample part".to_owned()),
        package_id: "PKG".to_owned(),
        height: Length::new(1.0, LengthUnit::Millimeters),
        through_board_depth: Length::new(0.0, LengthUnit::Millimeters),
        speed: 1.0,
        pick_retry_count: 0,
    }
}

fn sample_package(id: &str) -> PackageValues {
    PackageValues {
        id: id.to_owned(),
        description: Some("Sample package".to_owned()),
        tape_specification: Some("8mm".to_owned()),
        pick_vacuum_level: 0.5,
        place_blow_off_level: 0.25,
        compatible_nozzle_tip_ids: vec!["NT1".to_owned()],
        body_width: Length::new(1.0, LengthUnit::Millimeters),
        body_height: Length::new(0.5, LengthUnit::Millimeters),
    }
}

#[test]
fn parts_round_trip_on_copied_config_preserves_unrelated_xml() {
    let directory = tempfile::tempdir().unwrap();
    let fixtures = fixture_dir("JobProcessorTest");
    copy_dir_files(&fixtures, directory.path());
    let fixture_parts = fixtures.join("parts.xml");
    let fixture_before = fs::read(&fixture_parts).unwrap();
    let parts_path = directory.path().join("parts.xml");

    let source = fs::read_to_string(&parts_path).unwrap();
    let untouched = "   <part id=\"R0201-1K\" height-units=\"Millimeters\" height=\"0.25\" package-id=\"R0201\" speed=\"1.0\"/>";
    assert!(source.contains(untouched));
    let marked = source
        .replacen(
            "<openpnp-parts>",
            "<openpnp-parts>\n   <!-- keep this comment -->",
            1,
        )
        .replacen(
            "<part id=\"R0805-1K\" height-units=\"Millimeters\" height=\"1.0\" package-id=\"R0805\" speed=\"1.0\"/>",
            "<part id=\"R0805-1K\" legacy-extra=\"keep\" height-units=\"Millimeters\" height=\"1.0\" package-id=\"R0805\" speed=\"1.0\"/>",
            1,
        );
    assert!(marked.contains("<!-- keep this comment -->"));
    assert!(marked.contains("legacy-extra=\"keep\""));
    fs::write(&parts_path, &marked).unwrap();

    let configuration = Configuration::load(directory.path()).unwrap();
    let mut edited = PartValues::from(configuration.part("R0805-1K").unwrap());
    edited.name = Some("Edited \"0805\"".to_owned());
    edited.height = Length::new(1.25, LengthUnit::Millimeters);
    edited.through_board_depth = Length::new(250.0, LengthUnit::Microns);
    edited.speed = 2.5;
    edited.pick_retry_count = 2;
    update_part(&parts_path, &edited).unwrap();

    let updated = fs::read_to_string(&parts_path).unwrap();
    assert!(updated.contains("<!-- keep this comment -->"));
    assert!(updated.contains(untouched));
    assert!(updated.contains("legacy-extra=\"keep\""));
    assert!(updated.contains("name=\"Edited &quot;0805&quot;\""));

    let configuration = Configuration::load(directory.path()).unwrap();
    let reloaded = configuration.part("R0805-1K").unwrap();
    assert_eq!(reloaded.name.as_deref(), Some("Edited \"0805\""));
    assert_eq!(reloaded.height, Length::new(1.25, LengthUnit::Millimeters));
    assert_eq!(
        reloaded.through_board_depth,
        Length::new(250.0, LengthUnit::Microns)
    );
    assert_eq!(reloaded.speed, 2.5);
    assert_eq!(reloaded.pick_retry_count, 2);
    assert_eq!(PartValues::from(reloaded), edited);

    // A semantic no-op update must not rewrite source formatting.
    let before_noop = fs::read_to_string(&parts_path).unwrap();
    let untouched_values = PartValues::from(configuration.part("R0201-1K").unwrap());
    update_part(&parts_path, &untouched_values).unwrap();
    assert_eq!(fs::read_to_string(&parts_path).unwrap(), before_noop);
    let edited_values = PartValues::from(reloaded);
    update_part(&parts_path, &edited_values).unwrap();
    assert_eq!(fs::read_to_string(&parts_path).unwrap(), before_noop);

    let new_part = PartValues {
        id: "NEW-PART".to_owned(),
        name: Some("New part".to_owned()),
        package_id: "R0805".to_owned(),
        height: Length::new(0.5, LengthUnit::Millimeters),
        through_board_depth: Length::new(100.0, LengthUnit::Microns),
        speed: 1.5,
        pick_retry_count: 3,
    };
    add_part(&parts_path, &new_part).unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(
        PartValues::from(configuration.part("NEW-PART").unwrap()),
        new_part
    );
    let after_add = fs::read_to_string(&parts_path).unwrap();
    let error = add_part(&parts_path, &new_part).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate part ID"));
    assert_eq!(fs::read_to_string(&parts_path).unwrap(), after_add);

    remove_part(&parts_path, "NEW-PART").unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    assert!(configuration.part("NEW-PART").is_none());
    assert!(configuration.part("R0805-1K").is_some());
    let before_unknown = fs::read_to_string(&parts_path).unwrap();
    let error = remove_part(&parts_path, "MISSING").unwrap_err();
    assert!(format!("{error:#}").contains("unknown part"));
    assert_eq!(fs::read_to_string(&parts_path).unwrap(), before_unknown);
    assert_eq!(fs::read(&fixture_parts).unwrap(), fixture_before);
}

#[test]
fn packages_round_trip_on_copied_config_preserves_pads_and_legacy_markup() {
    let directory = tempfile::tempdir().unwrap();
    let fixtures = fixture_dir("JobProcessorTest");
    copy_dir_files(&fixtures, directory.path());
    let fixture_packages = fixtures.join("packages.xml");
    let fixture_before = fs::read(&fixture_packages).unwrap();
    let packages_path = directory.path().join("packages.xml");

    let source = fs::read_to_string(&packages_path).unwrap();
    let pad = "<pad name=\"1\" x=\"-0.825\" y=\"0.0\" width=\"0.35\" height=\"1.25\"";
    let outline = "<outline units=\"Millimeters\" />";
    assert!(source.contains(pad));
    assert!(source.contains(outline));
    let r0603_start = source.find("\t<package id=\"R0603\">").unwrap();
    let r0603_end = source.find("\t<package id=\"R0402\">").unwrap();
    let r0603_block = source[r0603_start..r0603_end].to_owned();
    let marked = source
        .replacen(
            "<openpnp-packages>",
            "<openpnp-packages>\n\t<!-- keep this comment -->",
            1,
        )
        .replacen(
            "<compatible-nozzle-tip-ids class=\"java.util.ArrayList\">",
            "<compatible-nozzle-tip-ids class=\"java.util.LinkedHashSet\">",
            1,
        );
    assert!(marked.contains("<!-- keep this comment -->"));
    fs::write(&packages_path, &marked).unwrap();

    let configuration = Configuration::load(directory.path()).unwrap();
    let mut edited = PackageValues::from(configuration.package("R0805").unwrap());
    edited.description = Some("Edited 0805".to_owned());
    edited.tape_specification = Some("8mm".to_owned());
    edited.pick_vacuum_level = 0.5;
    edited.place_blow_off_level = 0.25;
    edited.compatible_nozzle_tip_ids = vec!["NT1".to_owned(), "NT3".to_owned()];
    edited.body_width = Length::new(2.5, LengthUnit::Millimeters);
    edited.body_height = Length::new(1.5, LengthUnit::Millimeters);
    update_package(&packages_path, &edited).unwrap();

    let updated = fs::read_to_string(&packages_path).unwrap();
    assert!(updated.contains("<!-- keep this comment -->"));
    assert!(updated.contains(pad));
    assert!(updated.contains(outline));
    assert!(updated.contains(&r0603_block));
    assert!(updated.contains("class=\"java.util.LinkedHashSet\""));
    assert!(updated.contains("description=\"Edited 0805\""));
    assert!(updated.contains("tape-specification=\"8mm\""));

    let configuration = Configuration::load(directory.path()).unwrap();
    let reloaded = configuration.package("R0805").unwrap();
    assert_eq!(PackageValues::from(reloaded), edited);
    assert_eq!(reloaded.footprint.pads.len(), 2);
    assert_eq!(reloaded.footprint.pads[0].x, -0.825);
    assert_eq!(
        reloaded.compatible_nozzle_tip_ids,
        edited.compatible_nozzle_tip_ids
    );

    // A semantic no-op update must not rewrite source formatting, including
    // untouched R0603 and the already edited R0805 entry.
    let before_noop = fs::read_to_string(&packages_path).unwrap();
    let r0603_values = PackageValues::from(configuration.package("R0603").unwrap());
    update_package(&packages_path, &r0603_values).unwrap();
    assert_eq!(fs::read_to_string(&packages_path).unwrap(), before_noop);
    update_package(&packages_path, &edited).unwrap();
    assert_eq!(fs::read_to_string(&packages_path).unwrap(), before_noop);

    let new_package = PackageValues {
        id: "NEW-PKG".to_owned(),
        description: Some("New package".to_owned()),
        tape_specification: Some("12mm".to_owned()),
        pick_vacuum_level: 0.75,
        place_blow_off_level: 0.1,
        compatible_nozzle_tip_ids: vec!["NT2".to_owned(), "NT1".to_owned()],
        body_width: Length::new(3.0, LengthUnit::Millimeters),
        body_height: Length::new(2.0, LengthUnit::Millimeters),
    };
    add_package(&packages_path, &new_package).unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    let added = configuration.package("NEW-PKG").unwrap();
    assert_eq!(PackageValues::from(added), new_package);
    assert!(added.footprint.pads.is_empty());
    let after_add = fs::read_to_string(&packages_path).unwrap();
    assert!(after_add.contains("class=\"java.util.ArrayList\""));
    let error = add_package(&packages_path, &new_package).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate package ID"));
    assert_eq!(fs::read_to_string(&packages_path).unwrap(), after_add);

    // Clearing compatible tips removes the list without touching pads or size.
    let mut cleared = edited.clone();
    cleared.compatible_nozzle_tip_ids.clear();
    update_package(&packages_path, &cleared).unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    let reloaded = configuration.package("R0805").unwrap();
    assert!(reloaded.compatible_nozzle_tip_ids.is_empty());
    assert_eq!(reloaded.footprint.pads.len(), 2);
    let cleared_source = fs::read_to_string(&packages_path).unwrap();
    assert!(!cleared_source.contains("java.util.LinkedHashSet"));
    assert!(cleared_source.contains(pad));

    remove_package(&packages_path, "NEW-PKG").unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    assert!(configuration.package("NEW-PKG").is_none());
    assert!(configuration.package("R0805").is_some());
    let before_unknown = fs::read_to_string(&packages_path).unwrap();
    let error = remove_package(&packages_path, "MISSING").unwrap_err();
    assert!(format!("{error:#}").contains("unknown package"));
    assert_eq!(fs::read_to_string(&packages_path).unwrap(), before_unknown);
    assert_eq!(fs::read(&fixture_packages).unwrap(), fixture_before);
}

#[test]
fn package_footprint_is_added_only_when_needed_and_keeps_other_markup() {
    let source = "<openpnp-packages>\n   <!-- keep -->\n   <package id=\"P\">\n      <outline units=\"Millimeters\"/>\n      <footprint units=\"Millimeters\">\n         <pad name=\"1\" x=\"1\" y=\"2\" width=\"3\" height=\"4\"/>\n      </footprint>\n   </package>\n   <package id=\"BARE\"/>\n</openpnp-packages>\n";
    let no_op_values = PackageValues {
        id: "P".to_owned(),
        description: None,
        tape_specification: None,
        pick_vacuum_level: 0.0,
        place_blow_off_level: 0.0,
        compatible_nozzle_tip_ids: Vec::new(),
        body_width: Length::new(0.0, LengthUnit::Millimeters),
        body_height: Length::new(0.0, LengthUnit::Millimeters),
    };
    let no_op = update_package_xml(source, &no_op_values).unwrap();
    assert_eq!(no_op, source);

    let mut values = sample_package("P");
    values.body_width = Length::new(2.0, LengthUnit::Millimeters);
    values.body_height = Length::new(1.5, LengthUnit::Millimeters);
    values.compatible_nozzle_tip_ids = vec!["NT1".to_owned()];
    let updated = update_package_xml(source, &values).unwrap();
    assert!(updated.contains("<!-- keep -->"));
    assert!(updated.contains("<outline units=\"Millimeters\"/>"));
    assert!(updated.contains("<pad name=\"1\" x=\"1\" y=\"2\" width=\"3\" height=\"4\"/>"));
    assert!(updated.contains("body-width=\"2\""));
    assert!(updated.contains("body-height=\"1.5\""));
    assert!(updated.contains("<string>NT1</string>"));
    let configuration_dir = tempfile::tempdir().unwrap();
    let fixtures = fixture_dir("JobProcessorTest");
    copy_dir_files(&fixtures, configuration_dir.path());
    fs::write(configuration_dir.path().join("packages.xml"), &updated).unwrap();
    let configuration = Configuration::load(configuration_dir.path()).unwrap();
    let reloaded = configuration.package("P").unwrap();
    assert_eq!(reloaded.footprint.pads.len(), 1);
    assert_eq!(PackageValues::from(reloaded), values);

    // A package without a footprint gets one once dimensions are set; both
    // footprint and tip list can be appended to a self-closing entry.
    let mut bare = sample_package("BARE");
    bare.compatible_nozzle_tip_ids = vec!["NT2".to_owned()];
    let updated = update_package_xml(source, &bare).unwrap();
    let bare_snippet = &updated[updated.find("id=\"BARE\"").unwrap()..];
    assert!(
        bare_snippet
            .contains("<footprint units=\"Millimeters\" body-width=\"1\" body-height=\"0.5\"/>")
    );
    assert!(bare_snippet.contains(
        "<compatible-nozzle-tip-ids class=\"java.util.ArrayList\"><string>NT2</string></compatible-nozzle-tip-ids>"
    ));
    fs::write(configuration_dir.path().join("packages.xml"), &updated).unwrap();
    let configuration = Configuration::load(configuration_dir.path()).unwrap();
    let reloaded = configuration.package("BARE").unwrap();
    assert_eq!(reloaded.footprint.body_width, 1.0);
    assert_eq!(reloaded.compatible_nozzle_tip_ids, vec!["NT2"]);
}

#[test]
fn catalog_add_preserves_unknown_top_level_elements() {
    let parts_source =
        "<openpnp-parts>\n   <!-- keep -->\n   <future-node value=\"x\"/>\n</openpnp-parts>\n";
    let updated = add_part_xml(parts_source, &sample_part("P1")).unwrap();
    assert!(updated.contains("<!-- keep -->"));
    assert!(updated.contains("<future-node value=\"x\"/>"));
    assert!(updated.contains("id=\"P1\""));
    assert_eq!(
        remove_part_xml(&updated, "P1").unwrap().trim(),
        parts_source.trim()
    );

    let packages_source = "<openpnp-packages>\n   <!-- keep -->\n   <future-node value=\"x\"/>\n</openpnp-packages>\n";
    let updated = add_package_xml(packages_source, &sample_package("PK1")).unwrap();
    assert!(updated.contains("<!-- keep -->"));
    assert!(updated.contains("<future-node value=\"x\"/>"));
    assert!(updated.contains("id=\"PK1\""));
    assert_eq!(
        remove_package_xml(&updated, "PK1").unwrap().trim(),
        packages_source.trim()
    );
}

#[test]
fn invalid_edits_are_rejected_without_changing_files() {
    let valid_part = sample_part("P1");
    for mutate in [
        (|part: &mut PartValues| part.id.clear()) as fn(&mut PartValues),
        |part| part.id = " P1 ".to_owned(),
        |part| part.id = "P\n1".to_owned(),
        |part| part.name = Some("bad\u{7}".to_owned()),
        |part| part.package_id = "bad\tpackage".to_owned(),
        |part| part.height = Length::new(-1.0, LengthUnit::Millimeters),
        |part| part.height = Length::from_optional_units(1.0, None),
        |part| part.through_board_depth = Length::new(f64::NAN, LengthUnit::Millimeters),
        |part| part.speed = 0.0,
        |part| part.speed = f64::INFINITY,
    ] {
        let mut part = valid_part.clone();
        mutate(&mut part);
        assert!(part.validate().is_err());
    }

    let valid_package = sample_package("PK1");
    for mutate in [
        (|package: &mut PackageValues| package.id.clear()) as fn(&mut PackageValues),
        |package| package.id = "PK1 ".to_owned(),
        |package| package.description = Some("bad\u{1}".to_owned()),
        |package| package.tape_specification = Some("bad\n".to_owned()),
        |package| package.pick_vacuum_level = f64::NAN,
        |package| package.place_blow_off_level = f64::INFINITY,
        |package| package.body_width = Length::new(-0.1, LengthUnit::Millimeters),
        |package| package.body_height = Length::new(0.1, LengthUnit::Inches),
        |package| package.compatible_nozzle_tip_ids = vec!["".to_owned()],
        |package| package.compatible_nozzle_tip_ids = vec!["NT1 ".to_owned()],
        |package| package.compatible_nozzle_tip_ids = vec!["NT1".to_owned(), "NT1".to_owned()],
        |package| package.compatible_nozzle_tip_ids = vec!["NT\u{2}".to_owned()],
    ] {
        let mut package = valid_package.clone();
        mutate(&mut package);
        assert!(package.validate().is_err());
    }

    let part_source = "<openpnp-parts>\n   <part id=\"P1\" height-units=\"Millimeters\" height=\"1.0\" package-id=\"PKG\" speed=\"1.0\"/>\n</openpnp-parts>\n";
    let package_source = "<openpnp-packages>\n   <package id=\"PK1\" description=\"Sample\">\n      <footprint units=\"Millimeters\" body-width=\"1.0\" body-height=\"0.5\"/>\n      <compatible-nozzle-tip-ids class=\"java.util.ArrayList\"><string>NT1</string></compatible-nozzle-tip-ids>\n   </package>\n</openpnp-packages>\n";

    let mut unknown = valid_part.clone();
    unknown.id = "MISSING".to_owned();
    let error = update_part_xml(part_source, &unknown).unwrap_err();
    assert!(format!("{error:#}").contains("unknown part"));
    let error = remove_part_xml(part_source, "MISSING").unwrap_err();
    assert!(format!("{error:#}").contains("unknown part"));

    let mut unknown = valid_package.clone();
    unknown.id = "MISSING".to_owned();
    let error = update_package_xml(package_source, &unknown).unwrap_err();
    assert!(format!("{error:#}").contains("unknown package"));
    let error = remove_package_xml(package_source, "MISSING").unwrap_err();
    assert!(format!("{error:#}").contains("unknown package"));

    let duplicate_parts = "<openpnp-parts>\n   <part id=\"P1\" height=\"1\"/>\n   <part id=\"P1\" height=\"2\"/>\n</openpnp-parts>\n";
    let error = add_part_xml(duplicate_parts, &sample_part("P2")).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate part ID"));
    let error = update_part_xml(duplicate_parts, &valid_part).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate part ID"));

    let duplicate_packages = "<openpnp-packages>\n   <package id=\"PK1\"/>\n   <package id=\"PK1\"/>\n</openpnp-packages>\n";
    let error = add_package_xml(duplicate_packages, &sample_package("PK2")).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate package ID"));
    let error = update_package_xml(duplicate_packages, &valid_package).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate package ID"));

    assert!(update_part_xml("<not-xml", &valid_part).is_err());
    assert!(update_part_xml("<openpnp-packages/>", &valid_part).is_err());
    assert!(update_package_xml("<openpnp-parts/>", &valid_package).is_err());
    assert!(remove_part_xml("<openpnp-parts><part height=\"1\"/></openpnp-parts>", "P1").is_err());
    assert!(remove_package_xml("<openpnp-packages><package/></openpnp-packages>", "PK1").is_err());

    let directory = tempfile::tempdir().unwrap();
    let parts_path = directory.path().join("parts.xml");
    let packages_path = directory.path().join("packages.xml");
    fs::write(&parts_path, part_source).unwrap();
    fs::write(&packages_path, package_source).unwrap();
    let parts_before = fs::read(&parts_path).unwrap();
    let packages_before = fs::read(&packages_path).unwrap();

    let mut bad_part = valid_part.clone();
    bad_part.speed = 0.0;
    assert!(update_part(&parts_path, &bad_part).is_err());
    assert_eq!(fs::read(&parts_path).unwrap(), parts_before);
    assert!(add_part(&parts_path, &valid_part).is_err());
    assert_eq!(fs::read(&parts_path).unwrap(), parts_before);
    assert!(remove_part(&parts_path, "MISSING").is_err());
    assert_eq!(fs::read(&parts_path).unwrap(), parts_before);

    let mut bad_package = valid_package.clone();
    bad_package.compatible_nozzle_tip_ids = vec!["NT1".to_owned(), "NT1".to_owned()];
    assert!(update_package(&packages_path, &bad_package).is_err());
    assert_eq!(fs::read(&packages_path).unwrap(), packages_before);
    assert!(add_package(&packages_path, &valid_package).is_err());
    assert_eq!(fs::read(&packages_path).unwrap(), packages_before);
    assert!(remove_package(&packages_path, "MISSING").is_err());
    assert_eq!(fs::read(&packages_path).unwrap(), packages_before);
}

#[test]
fn add_creates_missing_catalogs_while_updates_require_the_file() {
    let directory = tempfile::tempdir().unwrap();
    let fixtures = fixture_dir("JobProcessorTest");
    fs::copy(
        fixtures.join("machine.xml"),
        directory.path().join("machine.xml"),
    )
    .unwrap();
    let parts_path = directory.path().join("parts.xml");
    let packages_path = directory.path().join("packages.xml");
    assert!(!parts_path.exists());
    assert!(!packages_path.exists());

    let part = sample_part("P1");
    let package = sample_package("PK1");
    add_part(&parts_path, &part).unwrap();
    add_package(&packages_path, &package).unwrap();
    let configuration = Configuration::load(directory.path()).unwrap();
    assert_eq!(PartValues::from(configuration.part("P1").unwrap()), part);
    assert_eq!(
        PackageValues::from(configuration.package("PK1").unwrap()),
        package
    );

    let missing_directory = tempfile::tempdir().unwrap();
    let missing_parts = missing_directory.path().join("parts.xml");
    let missing_packages = missing_directory.path().join("packages.xml");
    assert!(
        format!("{:#}", update_part(&missing_parts, &part).unwrap_err()).contains("does not exist")
    );
    assert!(
        format!("{:#}", remove_part(&missing_parts, "P1").unwrap_err()).contains("does not exist")
    );
    assert!(
        format!(
            "{:#}",
            update_package(&missing_packages, &package).unwrap_err()
        )
        .contains("does not exist")
    );
    assert!(
        format!(
            "{:#}",
            remove_package(&missing_packages, "PK1").unwrap_err()
        )
        .contains("does not exist")
    );
}

#[test]
fn copied_default_config_catalogs_round_trip_through_configuration() {
    let directory = tempfile::tempdir().unwrap();
    let defaults = default_config_dir();
    copy_dir_files(&defaults, directory.path());
    let original_parts = fs::read(defaults.join("parts.xml")).unwrap();
    let original_packages = fs::read(defaults.join("packages.xml")).unwrap();

    let configuration = Configuration::load(directory.path()).unwrap();
    let mut part_ids: Vec<String> = configuration.parts().keys().cloned().collect();
    part_ids.sort();
    let part_id = part_ids.first().unwrap().clone();
    let mut edited_part = PartValues::from(configuration.part(&part_id).unwrap());
    edited_part.name = Some("Round trip part".to_owned());
    edited_part.speed = 1.25;
    update_part(directory.path().join("parts.xml"), &edited_part).unwrap();

    let mut package_ids: Vec<String> = configuration.packages_catalog().keys().cloned().collect();
    package_ids.sort();
    let package_id = package_ids.first().unwrap().clone();
    let mut edited_package = PackageValues::from(configuration.package(&package_id).unwrap());
    edited_package.description = Some("Round trip package".to_owned());
    edited_package.tape_specification = Some("8mm".to_owned());
    update_package(directory.path().join("packages.xml"), &edited_package).unwrap();

    let reloaded = Configuration::load(directory.path()).unwrap();
    assert_eq!(
        PartValues::from(reloaded.part(&part_id).unwrap()),
        edited_part
    );
    assert_eq!(
        PackageValues::from(reloaded.package(&package_id).unwrap()),
        edited_package
    );
    assert_eq!(
        fs::read(defaults.join("parts.xml")).unwrap(),
        original_parts
    );
    assert_eq!(
        fs::read(defaults.join("packages.xml")).unwrap(),
        original_packages
    );
}
