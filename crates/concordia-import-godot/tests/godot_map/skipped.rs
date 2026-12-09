//! Folders Godot leaves out of a project (M21 21.2): one with a `.gdignore`, and one holding its
//! own `project.godot` (a vendored checkout's test project). Neither is read, and each is one
//! `Info` entry.

use concordia_interchange::*;

use crate::support::*;

const SCENE: &str = "[gd_scene format=3]\n\n[node name=\"Main\" type=\"Node3D\"]\n";
const UID: &str = "uid://bnested1234\n";

/// A project with its own `main.tscn`, a nested project with another, and an ignored folder.
fn project() -> Project {
    let p = Project::new();
    p.write("main.tscn", SCENE);
    p.write(
        "vendor/lib/test/project/project.godot",
        "config_version=5\n",
    );
    p.write("vendor/lib/test/project/main.tscn", SCENE);
    p.write("vendor/lib/test/project/deeper/other.tscn", SCENE);
    p.write("vendor/lib/test/project/main.gd.uid", UID);
    p.write("raw/.gdignore", "");
    p.write("raw/broken.tscn", "not a scene at all");
    p.write("raw/sub/also.tscn", SCENE);
    p
}

fn skipped(doc: &IxDocument) -> Vec<(&str, &str, Severity)> {
    doc.report
        .entries
        .iter()
        .filter(|e| matches!(e.feature.as_str(), "gdignore" | "nested_project"))
        .map(|e| (e.source_ref.file.as_str(), e.feature.as_str(), e.severity))
        .collect()
}

#[test]
fn nested_projects_and_gdignore_folders_are_not_read() {
    let doc = project().read();
    let scenes: Vec<&str> = doc.scenes.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(scenes, ["godot:res://main.tscn"]);
    assert!(
        doc.report
            .entries
            .iter()
            .all(|e| !e.source_ref.file.contains("raw/") || e.feature == "gdignore"),
        "nothing inside the ignored folder is parsed: {:?}",
        doc.report.entries
    );
}

#[test]
fn each_skipped_folder_is_one_info_entry() {
    let doc = project().read();
    assert_eq!(
        skipped(&doc),
        [
            ("res://raw/", "gdignore", Severity::Info),
            (
                "res://vendor/lib/test/project/",
                "nested_project",
                Severity::Info
            ),
        ]
    );
}

#[test]
fn the_import_plans_only_the_outer_project() {
    let p = project();
    let plan = p.lower(&p.read());
    let scenes: Vec<&str> = plan
        .files
        .iter()
        .map(|f| f.path.as_str())
        .filter(|f| f.contains("/scenes/"))
        .collect();
    assert_eq!(scenes, ["imported/godot/scenes/main.scene.ron"]);
    assert_eq!(plan.report.summary.blocked, 0, "{:?}", plan.report.entries);
}

#[test]
fn the_root_itself_is_never_skipped() {
    let p = Project::new();
    p.write(".gdignore", "");
    p.write("main.tscn", SCENE);
    let doc = p.read();
    assert_eq!(
        doc.scenes.len(),
        1,
        "a root .gdignore doesn't hide the project"
    );
    assert!(skipped(&doc).is_empty());
}
