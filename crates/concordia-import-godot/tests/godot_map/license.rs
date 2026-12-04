//! Godot licence evidence (M5 5.13): addon licence files, `plugin.cfg` metadata, the addon
//! folder itself and `project.godot` credits. Facts with a confidence, never a verdict.

use std::path::Path;

use concordia_interchange::IxFormat;
use concordia_interchange::license::{
    Confidence, EvidenceKind, LicenseDeclarations, LicenseFinding, LicenseOrigin, LicenseScan,
    LicenseSubject, build_report,
};

use crate::support::{Project, format};

const MIT: &str = "MIT License\n\nCopyright (c) 2026 The Concordia authors\n";

fn evidence(root: &Path) -> Vec<LicenseFinding> {
    format()
        .license_evidence(root, &LicenseScan::default())
        .unwrap()
}

fn about<'f>(found: &'f [LicenseFinding], subject: &str, kind: EvidenceKind) -> &'f LicenseFinding {
    found
        .iter()
        .find(|f| f.subject == subject && f.evidence.kind == kind)
        .unwrap_or_else(|| panic!("no {kind:?} about {subject}: {found:#?}"))
}

#[test]
fn godot_addon_license_file_is_medium_confidence() {
    let p = Project::new();
    p.write("addons/trees/LICENSE.md", MIT);
    p.write("addons/trees/tree.gd", "extends Node3D\n");
    let found = evidence(p.path());
    let f = about(
        &found,
        "godot:res://addons/trees/",
        EvidenceKind::LicenseFile,
    );
    assert_eq!(f.evidence.confidence, Confidence::Medium);
    assert_eq!(
        f.evidence.suggests,
        LicenseOrigin::GodotAddon {
            name: "trees".into(),
            license_file: Some("res://addons/trees/LICENSE.md".into()),
        }
    );
    assert!(
        f.evidence.detail.contains("\"MIT License\""),
        "the first line is quoted, not interpreted: {}",
        f.evidence.detail
    );
    // Other spellings count too; a file that merely mentions licences doesn't.
    let p = Project::new();
    p.write("addons/a/licence.txt", "Zlib\n");
    p.write("addons/b/COPYING", "GPL\n");
    p.write("addons/c/license_notes.gd", "extends Node\n");
    let found = evidence(p.path());
    about(&found, "godot:res://addons/a/", EvidenceKind::LicenseFile);
    about(&found, "godot:res://addons/b/", EvidenceKind::LicenseFile);
    assert!(
        !found.iter().any(|f| f.subject == "godot:res://addons/c/"
            && f.evidence.kind == EvidenceKind::LicenseFile),
        "{found:#?}"
    );
}

#[test]
fn folder_heuristic_is_low_confidence() {
    let p = Project::new();
    p.write("addons/bare_tools/tool.gd", "extends Node\n");
    p.write("addons/README.md", "not an addon folder\n");
    let found = evidence(p.path());
    let f = about(
        &found,
        "godot:res://addons/bare_tools/",
        EvidenceKind::FolderName,
    );
    assert_eq!(f.evidence.confidence, Confidence::Low);
    assert_eq!(
        f.evidence.suggests,
        LicenseOrigin::GodotAddon {
            name: "bare_tools".into(),
            license_file: None,
        }
    );
    assert_eq!(found.len(), 1, "only the folder is evidence: {found:#?}");
    // No addons folder: nothing.
    assert!(evidence(Project::new().path()).is_empty());
}

#[test]
fn plugin_cfg_metadata_is_listed_as_low_confidence_asset_library() {
    let p = Project::new();
    p.write(
        "addons/trees/plugin.cfg",
        "[plugin]\n\nname=\"Tree Tools\"\ndescription=\"Trees\"\nauthor=\"Someone\"\nversion=\"1.2\"\nscript=\"plugin.gd\"\n",
    );
    let found = evidence(p.path());
    let f = about(
        &found,
        "godot:res://addons/trees/",
        EvidenceKind::PluginConfig,
    );
    assert_eq!(f.evidence.confidence, Confidence::Low);
    assert_eq!(
        f.evidence.suggests,
        LicenseOrigin::GodotAssetLibrary {
            name: "Tree Tools".into(),
            author: Some("Someone".into()),
            version: Some("1.2".into()),
        }
    );
    // A plugin.cfg that doesn't parse is evidence of nothing, and never an error.
    let p = Project::new();
    p.write("addons/broken/plugin.cfg", "[plugin\nname=");
    let found = evidence(p.path());
    assert!(
        !found
            .iter()
            .any(|f| f.evidence.kind == EvidenceKind::PluginConfig),
        "{found:#?}"
    );
}

#[test]
fn project_credit_settings_are_listed() {
    let p = Project::new();
    p.write(
        "project.godot",
        "config_version=5\n\n[application]\n\nconfig/name=\"Fixture\"\nconfig/credits=\"Rocks by A. Person (CC-BY-4.0)\"\n",
    );
    let found = evidence(p.path());
    let f = about(
        &found,
        "godot:res://project.godot",
        EvidenceKind::ProjectSetting,
    );
    assert_eq!(f.evidence.confidence, Confidence::Low);
    assert_eq!(f.evidence.suggests, LicenseOrigin::Unknown);
    assert!(
        f.evidence.detail.contains("application/config/credits"),
        "{f:#?}"
    );
    assert!(f.evidence.detail.contains("CC-BY-4.0"), "{f:#?}");
}

/// The Godot sample's report (its MIT `addons/grove_tools` plugin, every other asset unknown).
#[test]
fn license_report_matches_snapshot() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/godot-sample");
    let doc = format().read(&root).unwrap();
    let subject = LicenseSubject {
        importer: "godot",
        source: "Godot sample",
        assets: &doc.assets,
    };
    let report = build_report(subject, evidence(&root), &LicenseDeclarations::default()).unwrap();
    let addon = report
        .entries
        .iter()
        .find(|e| e.asset == "godot:res://addons/grove_tools/")
        .expect("the sample's addon is listed");
    assert_eq!(
        addon.origin,
        LicenseOrigin::GodotAddon {
            name: "grove_tools".into(),
            license_file: Some("res://addons/grove_tools/LICENSE".into()),
        }
    );
    insta::assert_snapshot!(report.to_ron().unwrap());
}

#[test]
fn quoted_line_hidden_folders_and_licence_settings() {
    let p = Project::new();
    p.write("addons/trees/LICENSE", "\n   \nZlib License\n");
    p.write("addons/.trash/LICENSE", "MIT\n");
    p.write(
        "project.godot",
        "config_version=5\n\n[application]\n\nconfig/name=\"Fixture\"\nconfig/license_note=\"Music: CC-BY-4.0\"\n",
    );
    let found = evidence(p.path());
    let f = about(
        &found,
        "godot:res://addons/trees/",
        EvidenceKind::LicenseFile,
    );
    assert!(
        f.evidence.detail.ends_with("first line \"Zlib License\""),
        "blank lines are skipped: {}",
        f.evidence.detail
    );
    assert!(
        !found.iter().any(|f| f.subject.contains(".trash")),
        "hidden folders are not addons: {found:#?}"
    );
    let setting = about(
        &found,
        "godot:res://project.godot",
        EvidenceKind::ProjectSetting,
    );
    assert!(
        setting
            .evidence
            .detail
            .contains("application/config/license_note"),
        "{setting:#?}"
    );
}
