//! Coverage guard for the Java/OpenCV vision parity manifest.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::Path;

use openpnp::model::CvPipeline;
use openpnp::vision::pipeline::{stage_catalog, stage_descriptor};
use serde::Deserialize;

/// Executable vision stages intentionally excluded from parity manifest
/// coverage. Add an entry only when no safe offline parity fixture can exist.
/// Each entry is `(stage class name, reason)`.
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

#[derive(Debug)]
struct CoverageCheck {
    manifest_errors: Vec<String>,
    exclusion_errors: Vec<String>,
    missing: Vec<&'static str>,
}

/// Resolve a saved stage class name to the catalog's canonical class name.
fn executable_stage_name(
    class_name: &str,
    executable: &BTreeSet<&'static str>,
) -> Option<&'static str> {
    if let Some(&resolved) = executable.get(class_name) {
        return Some(resolved);
    }
    let descriptor = stage_descriptor(class_name)?;
    executable.get(descriptor.class_name).copied()
}

fn check_manifest_coverage(
    executable: &BTreeSet<&'static str>,
    manifest: &Manifest,
    exclusions: &[(&str, &str)],
) -> CoverageCheck {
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
                    match executable_stage_name(&stage.class_name, executable) {
                        Some(class_name) => {
                            covered.insert(class_name);
                        }
                        None => manifest_errors.push(format!(
                            "[{}] enabled stage {:?} is not executable",
                            case.name, stage.class_name
                        )),
                    }
                }
            }
            Err(error) => manifest_errors.push(format!(
                "[{}] cannot parse pipeline XML: {error:#}",
                case.name
            )),
        }
    }

    let mut excluded = BTreeSet::new();
    let mut exclusion_errors = Vec::new();
    for &(class_name, reason) in exclusions {
        if class_name.trim().is_empty() {
            exclusion_errors.push("exclusion class name must not be empty".to_owned());
            continue;
        }
        if reason.trim().is_empty() {
            exclusion_errors.push(format!("exclusion {class_name:?} has an empty reason"));
        }
        let Some(resolved) = executable_stage_name(class_name, executable) else {
            exclusion_errors.push(format!(
                "exclusion {class_name:?} is not an executable vision stage"
            ));
            continue;
        };
        if !excluded.insert(resolved) {
            exclusion_errors.push(format!("duplicate exclusion for {class_name:?}"));
        }
        if covered.contains(resolved) {
            exclusion_errors.push(format!(
                "exclusion {class_name:?} is stale because the manifest already covers it"
            ));
        }
    }

    let mut missing = Vec::new();
    for class_name in executable {
        let class_name = *class_name;
        if !covered.contains(class_name) && !excluded.contains(class_name) {
            missing.push(class_name);
        }
    }

    CoverageCheck {
        manifest_errors,
        exclusion_errors,
        missing,
    }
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

    let check = check_manifest_coverage(&executable, &manifest, PARITY_STAGE_EXCLUSIONS);
    assert!(
        check.manifest_errors.is_empty(),
        "{} manifest error(s):\n{}",
        check.manifest_errors.len(),
        check.manifest_errors.join("\n")
    );
    assert!(
        check.exclusion_errors.is_empty(),
        "invalid PARITY_STAGE_EXCLUSIONS entries:\n{}",
        check.exclusion_errors.join("\n")
    );
    assert!(
        check.missing.is_empty(),
        "{} executable vision stage(s) are missing from the parity manifest and are not explicitly excluded:\n{}\n\
         Add a manifest case or add an explicit PARITY_STAGE_EXCLUSIONS entry with a reason.",
        check.missing.len(),
        check.missing.join("\n")
    );
}

#[test]
fn missing_executable_stage_fails_unless_explicitly_excluded() {
    const COVERED_STAGE: &str = "org.openpnp.vision.pipeline.stages.ConvertColor";
    const MISSING_STAGE: &str = "org.openpnp.vision.pipeline.stages.Threshold";

    let executable = BTreeSet::from([COVERED_STAGE, MISSING_STAGE]);
    let manifest = Manifest {
        cases: vec![ManifestCase {
            name: "covered_only".to_owned(),
            pipeline: format!(
                "<cv-pipeline><stages><cv-stage class=\"{COVERED_STAGE}\" name=\"gray\" enabled=\"true\" conversion=\"Bgr2Gray\"/></stages></cv-pipeline>"
            ),
        }],
    };

    let unexcluded = check_manifest_coverage(&executable, &manifest, &[]);
    assert!(unexcluded.manifest_errors.is_empty());
    assert!(unexcluded.exclusion_errors.is_empty());
    assert_eq!(unexcluded.missing, vec![MISSING_STAGE]);

    let excluded = check_manifest_coverage(
        &executable,
        &manifest,
        &[(
            MISSING_STAGE,
            "Synthetic exclusion used by this focused test.",
        )],
    );
    assert!(excluded.manifest_errors.is_empty());
    assert!(excluded.exclusion_errors.is_empty());
    assert!(excluded.missing.is_empty());
}

#[test]
fn short_stage_names_resolve_for_coverage_and_exclusions() {
    const COVERED_STAGE: &str = "org.openpnp.vision.pipeline.stages.ConvertColor";
    const MISSING_STAGE: &str = "org.openpnp.vision.pipeline.stages.Threshold";

    let executable = BTreeSet::from([COVERED_STAGE, MISSING_STAGE]);
    let manifest = Manifest {
        cases: vec![ManifestCase {
            name: "covered_by_short_name".to_owned(),
            pipeline: "<cv-pipeline><stages><cv-stage class=\"ConvertColor\" name=\"gray\" enabled=\"true\" conversion=\"Bgr2Gray\"/></stages></cv-pipeline>".to_owned(),
        }],
    };

    let check = check_manifest_coverage(
        &executable,
        &manifest,
        &[(
            "Threshold",
            "Synthetic exclusion used by this focused test.",
        )],
    );
    assert!(check.manifest_errors.is_empty());
    assert!(check.exclusion_errors.is_empty());
    assert!(check.missing.is_empty());
}

#[test]
fn reports_invalid_manifest_and_exclusion_entries() {
    const COVERED_STAGE: &str = "org.openpnp.vision.pipeline.stages.ConvertColor";
    const SECOND_STAGE: &str = "org.openpnp.vision.pipeline.stages.Threshold";
    const NON_EXECUTABLE_STAGE: &str = "org.openpnp.vision.pipeline.stages.SimpleOcr";

    fn pipeline(class_name: &str, name: &str, enabled: bool) -> String {
        format!(
            "<cv-pipeline><stages><cv-stage class=\"{class_name}\" name=\"{name}\" enabled=\"{enabled}\"/></stages></cv-pipeline>"
        )
    }

    let executable = BTreeSet::from([COVERED_STAGE, SECOND_STAGE]);
    let manifest = Manifest {
        cases: vec![
            ManifestCase {
                name: " ".to_owned(),
                pipeline: pipeline(COVERED_STAGE, "gray", true),
            },
            ManifestCase {
                name: "dup".to_owned(),
                pipeline: pipeline(COVERED_STAGE, "gray", true),
            },
            ManifestCase {
                name: "dup".to_owned(),
                pipeline: pipeline(SECOND_STAGE, "binary", true),
            },
            ManifestCase {
                name: "bad xml".to_owned(),
                pipeline: "<cv-pipeline><stages>".to_owned(),
            },
            ManifestCase {
                name: "non-executable".to_owned(),
                pipeline: pipeline(NON_EXECUTABLE_STAGE, "ocr", true),
            },
            ManifestCase {
                name: "disabled".to_owned(),
                pipeline: pipeline(NON_EXECUTABLE_STAGE, "ocr", false),
            },
        ],
    };

    let check = check_manifest_coverage(
        &executable,
        &manifest,
        &[
            ("", "reason"),
            (COVERED_STAGE, "   "),
            (COVERED_STAGE, "duplicate"),
            (NON_EXECUTABLE_STAGE, "not executable"),
        ],
    );

    let manifest_errors = check.manifest_errors.join("\n");
    assert!(manifest_errors.contains("case name must not be empty"));
    assert!(manifest_errors.contains("duplicate case name \"dup\""));
    assert!(manifest_errors.contains("[bad xml] cannot parse pipeline XML"));
    assert!(manifest_errors.contains("[non-executable] enabled stage"));
    assert_eq!(
        manifest_errors.matches("is not executable").count(),
        1,
        "{manifest_errors}"
    );
    assert!(check.missing.is_empty());

    let exclusion_errors = check.exclusion_errors.join("\n");
    assert!(exclusion_errors.contains("exclusion class name must not be empty"));
    assert!(exclusion_errors.contains("has an empty reason"));
    assert!(exclusion_errors.contains("duplicate exclusion"));
    assert!(exclusion_errors.contains("is stale because the manifest already covers it"));
    assert!(exclusion_errors.contains("is not an executable vision stage"));
}
