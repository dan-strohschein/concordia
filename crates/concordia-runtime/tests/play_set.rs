//! The play-time module set (M19 19.1a): a project's manifest builds its game modules and none of
//! the editor or agent tools, even when the manifest names them.

use concordia_runtime::Project;

const TOOL_MANIFEST: &str =
    "[project]\nname = \"t\"\n[assets]\n[studio]\ndir = \"studio\"\n[gen]\n";

fn module_names(manifest: &str) -> Vec<&'static str> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), manifest).unwrap();
    let project = Project::load(dir.path()).unwrap();
    project
        .modules()
        .unwrap()
        .iter()
        .map(|m| m.name())
        .collect()
}

#[test]
fn play_set_has_the_game_modules_and_no_tool_modules() {
    let names = module_names(TOOL_MANIFEST);
    assert!(names.contains(&"assets"), "{names:?}");
    for tool in ["import", "translate", "studio", "gen"] {
        assert!(!names.contains(&tool), "{tool} in the play set: {names:?}");
    }
}

#[test]
fn play_set_still_reads_the_tools_manifest_sections() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), TOOL_MANIFEST).unwrap();
    let project = Project::load(dir.path()).unwrap();
    assert!(project.manifest.studio.is_some());
    assert!(project.manifest.generators.is_some());
}
