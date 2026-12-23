//! Coverage guard for the Java/OpenCV vision parity manifest.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::Path;

use openpnp::model::CvPipeline;
use openpnp::vision::pipeline::stage_catalog;
use serde::Deserialize;

/// Executable vision stages intentionally excluded from parity manifest
/// coverage. Add an entry only when no safe offline parity fixture can exist.
/// Each entry is `(fully qualified stage class name, reason)`.
const PARITY_STAGE_EXCLUSIONS: &[(&str, &str)] = &[];

#[derive(Deserialize)]
struct Manifest {
    cases: Vec<ManifestCase>,
}

#[derive(Deserialize)]
struct ManifestCase {
    name: String,
    pipeline: String,
}

#[test]
fn manifest_covers_all_executable_vision_stages() {
    let manifest_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vision-parity/cases.json");
    let manifest_text = fs::read_to_string(&manifest_path)
        .unwrap_or_else(|error| panic!("read {}: {error}", manifest_path.display()));
    let manifest: Manifest = serde_json::from_str(&manifest_text)
        .unwrap_or_else(|error| panic!("parse {}: {error}", manifest_path.display()));

    let executable: BTreeSet<&'static str> = stage_catalog()
        .iter()
        .filter(|descriptor| descriptor.is_executable())
        .map(|descriptor| descriptor.class_name)
        .collect();

    let mut covered = BTreeSet::new();
    let mut seen_names = HashSet::new();
    let mut manifest_errors = Vec::new();
    for case in &manifest.cases {
        if case.name.trim().is_empty() {
            manifest_errors.push("case name must not be empty".to_owned());
        } else if !seen_names.insert(case.name.as_str()) {
            manifest_errors.push(format!("duplicate case name {:?}", case.name));
        }
        match CvPipeline::from_xml_str(&case.pipeline) {
            Ok(pipeline) => {
                for stage in &pipeline.stages {
                    if !stage.enabled {
                        continue;
                    }
                    if !executable.contains(stage.class_name.as_str()) {
                        manifest_errors.push(format!(
                            "[{}] enabled stage {:?} is not executable",
                            case.name, stage.class_name
                        ));
                    } else {
                        covered.insert(stage.class_name.clone());
                    }
                }
            }
            Err(error) => manifest_errors.push(format!(
                "[{}] cannot parse pipeline XML: {error:#}",
                case.name
            )),
        }
    }
    assert!(
        manifest_errors.is_empty(),
        "{} manifest error(s):\n{}",
        manifest_errors.len(),
        manifest_errors.join("\n")
    );

    let mut exclusions = BTreeMap::new();
    let mut exclusion_errors = Vec::new();
    for &(class_name, reason) in PARITY_STAGE_EXCLUSIONS {
        if reason.trim().is_empty() {
            exclusion_errors.push(format!("exclusion {class_name:?} has an empty reason"));
        }
        if exclusions.insert(class_name, reason).is_some() {
            exclusion_errors.push(format!("duplicate exclusion for {class_name:?}"));
        }
        if !executable.contains(class_name) {
            exclusion_errors.push(format!(
                "exclusion {class_name:?} is not an executable vision stage"
            ));
        }
        if covered.contains(class_name) {
            exclusion_errors.push(format!(
                "exclusion {class_name:?} is stale because the manifest already covers it"
            ));
        }
    }
    assert!(
        exclusion_errors.is_empty(),
        "invalid PARITY_STAGE_EXCLUSIONS entries:\n{}",
        exclusion_errors.join("\n")
    );

    let mut missing = Vec::new();
    for class_name in &executable {
        let class_name = *class_name;
        if !covered.contains(class_name) && !exclusions.contains_key(class_name) {
            missing.push(class_name);
        }
    }
    assert!(
        missing.is_empty(),
        "{} executable vision stage(s) are missing from the parity manifest and are not explicitly excluded:\n{}\n\
         Add a manifest case or add an explicit PARITY_STAGE_EXCLUSIONS entry with a reason.",
        missing.len(),
        missing.join("\n")
    );
}
