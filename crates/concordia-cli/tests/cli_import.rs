//! `concordia import` (M1 phase 1.4).

mod common;

use common::{run, stderr, stdout};

#[test]
fn import_writes_sidecars_and_prints_ids() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../concordia-import-gltf/tests/fixtures/two_nodes.gltf");
    std::fs::copy(fixture, dir.path().join("two_nodes.gltf")).unwrap();
    let output = run(
        &[
            "import",
            "--project",
            dir.path().to_str().unwrap(),
            "two_nodes.gltf",
        ],
        dir.path(),
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).starts_with("two_nodes.gltf asset:"),
        "{}",
        stdout(&output)
    );
    assert!(dir.path().join("two_nodes.gltf.import.ron").is_file());
    let missing = run(
        &[
            "import",
            "--project",
            dir.path().to_str().unwrap(),
            "nope.png",
        ],
        dir.path(),
    );
    assert_eq!(missing.status.code(), Some(1), "{}", stderr(&missing));
}

#[test]
fn import_handles_fbx() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/fbx/static_quad.fbx");
    std::fs::copy(fixture, dir.path().join("static_quad.fbx")).unwrap();
    let output = run(
        &[
            "import",
            "--project",
            dir.path().to_str().unwrap(),
            "static_quad.fbx",
        ],
        dir.path(),
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).starts_with("static_quad.fbx asset:"),
        "{}",
        stdout(&output)
    );
    assert!(dir.path().join("static_quad.fbx.import.ron").is_file());
}

#[test]
fn import_handles_sounds_and_themes() {
    // The engine imports sounds (`sound`) and themes (`theme`) through `[assets]`; the CLI must
    // register the same importers (M2 phase 2.10b): a 1 s Ogg tone and a one-class theme.
    let dir = tempfile::tempdir().unwrap();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/audio/tone-440.ogg");
    std::fs::copy(fixture, dir.path().join("tone.ogg")).unwrap();
    std::fs::write(
        dir.path().join("hud.theme.ron"),
        "Theme(classes: {\"label\": (base: (font_size: Some(18.0)))})\n",
    )
    .unwrap();
    let output = run(
        &[
            "import",
            "--project",
            dir.path().to_str().unwrap(),
            "tone.ogg",
            "hud.theme.ron",
        ],
        dir.path(),
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.starts_with("tone.ogg asset:"), "{text}");
    assert!(text.contains("\nhud.theme.ron asset:"), "{text}");
    assert!(dir.path().join("tone.ogg.import.ron").is_file());
    assert!(dir.path().join("hud.theme.ron.import.ron").is_file());
}

/// `concordia import <format> <dir>` (M5 5.1): a registered source format imports a whole
/// folder through `import.run`, as one transaction by the CLI's actor.
#[test]
fn import_format_folder_writes_scene_report_and_provenance() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
    let source = tempfile::tempdir().unwrap();
    let doc = serde_json::json!({
        "schema_version": "1.0",
        "source": {"Other": {"name": "cli test"}},
        "coordinate_system": {"handedness": "Right", "up": "PosY", "forward": "NegZ", "meters_per_unit": 1.0},
        "scenes": [{"id": "level", "name": "level", "nodes": [{
            "id": "root", "name": "Root", "parent": null,
            "transform": {"translation": [0.0, 1.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "tags": [], "layer": null,
            "components": [{"Unknown": {"source_type": "Path3D", "raw": {}}}],
            "prefab_instance": null
        }]}]
    });
    std::fs::write(source.path().join("interchange.json"), doc.to_string()).unwrap();
    let output = run(
        &[
            "import",
            "interchange",
            source.path().to_str().unwrap(),
            "--dest",
            "imported/demo",
            "--project",
            project.path().to_str().unwrap(),
        ],
        project.path(),
    );
    assert!(output.status.success(), "{}", stderr(&output));
    for file in [
        "imported/demo/scenes/level.scene.ron",
        "imported/demo/import-report.ron",
        "imported/demo/import-provenance.ron",
    ] {
        assert!(project.path().join(file).is_file(), "{file}");
    }
    let out = stdout(&output);
    assert!(out.contains("imported/demo/import-report.ron"), "{out}");
    assert!(out.contains("1 dropped"), "{out}");
    // An unknown format is not mistaken for a file to import.
    let unknown = run(
        &[
            "import",
            "nosuch",
            source.path().to_str().unwrap(),
            "--project",
            project.path().to_str().unwrap(),
        ],
        project.path(),
    );
    assert_eq!(unknown.status.code(), Some(1), "{}", stderr(&unknown));
    assert!(
        !stderr(&unknown).contains("unknown import format"),
        "an unregistered name is a file path, not a format: {}",
        stderr(&unknown)
    );
    assert!(stderr(&unknown).contains("nosuch"), "{}", stderr(&unknown));
}

/// `concordia import godot examples/godot-sample` (M5 5.4b): the sample project imports whole —
/// scenes, materials, the input map, units for its scripts, the report and provenance.
#[test]
fn import_godot_sample_project() {
    let project = tempfile::tempdir().unwrap();
    // `[vfx]` registers the effect importer the sample's particles need (M11 11.5).
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n[vfx]\n").unwrap();
    let sample =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/godot-sample");
    let output = run(
        &[
            "import",
            "godot",
            sample.to_str().unwrap(),
            "--dest",
            "imported/sample",
            "--project",
            project.path().to_str().unwrap(),
        ],
        project.path(),
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("imported/sample/import-report.ron"), "{out}");
    assert!(
        !out.contains(" 0 materials"),
        "the sample's materials import: {out}"
    );
    for file in [
        "imported/sample/scenes/grove.scene.ron",
        "imported/sample/scenes/pickup.scene.ron",
        "imported/sample/project.input.ron",
        "imported/sample/import-report.ron",
        "imported/sample/import-provenance.ron",
        "port/units/scripts/game_state.gd.unit.ron",
    ] {
        assert!(project.path().join(file).is_file(), "{file}\n{out}");
    }
    let input =
        std::fs::read_to_string(project.path().join("imported/sample/project.input.ron")).unwrap();
    assert!(input.contains("move_forward"), "{input}");
    let unit = std::fs::read_to_string(
        project
            .path()
            .join("port/units/scripts/game_state.gd.unit.ron"),
    )
    .unwrap();
    assert!(
        unit.contains("GameState"),
        "the autoload is a singleton: {unit}"
    );
}

#[test]
fn import_without_the_vfx_module_names_it() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
    let sample =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/godot-sample");
    let output = run(
        &[
            "import",
            "godot",
            sample.to_str().unwrap(),
            "--dest",
            "imported/sample",
            "--project",
            project.path().to_str().unwrap(),
        ],
        project.path(),
    );
    assert!(
        !output.status.success(),
        "the sample's particles need [vfx]"
    );
    let err = stderr(&output);
    assert!(
        err.contains("need the `[vfx]` module") && err.contains("concordia.toml"),
        "{err}"
    );
}

/// `concordia import unreal tests/fixtures/unreal/sample.ixbundle` (M5 5.11): the bundle imports
/// whole — the level, materials, terrain chunks with their splat material, the report.
#[test]
fn import_unreal_sample_bundle() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/unreal/sample.ixbundle");
    let output = run(
        &[
            "import",
            "unreal",
            sample.to_str().unwrap(),
            "--dest",
            "imported/courtyard",
            "--project",
            project.path().to_str().unwrap(),
        ],
        project.path(),
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    for file in [
        "imported/courtyard/scenes/Courtyard.scene.ron",
        "imported/courtyard/terrain/Landscape_1/chunk_0_0.glb",
        "imported/courtyard/terrain/Landscape_1/mix_1.png",
        "imported/courtyard/terrain/Landscape_1.terrain_splat4.material.ron",
        "imported/courtyard/import-report.ron",
    ] {
        assert!(project.path().join(file).is_file(), "{file}\n{out}");
    }
}

/// Waits for `child`, failing if it takes longer than `limit` (it would be blocked on stdin).
fn wait_unblocked(
    mut child: std::process::Child,
    limit: std::time::Duration,
) -> std::process::Output {
    let start = std::time::Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > limit {
            child.kill().unwrap();
            panic!("the import waited on stdin for more than {limit:?}");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    child.wait_with_output().unwrap()
}

/// M5 5.13: an import prints a licence summary and never waits on it; `--require-license-ack`
/// pauses for a "yes" on stdin, and anything else stops before writing.
#[test]
fn import_never_blocks_on_license_without_ack_flag() {
    use std::io::Write as _;
    use std::process::Stdio;
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/unreal/sample.ixbundle");
    let spawn = |dest: &str, ack: bool| {
        let mut cmd = common::concordia();
        cmd.args(["import", "unreal", sample.to_str().unwrap(), "--dest", dest])
            .args(["--project", project.path().to_str().unwrap()])
            .current_dir(project.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if ack {
            cmd.arg("--require-license-ack");
        }
        cmd.spawn().unwrap()
    };
    let limit = std::time::Duration::from_secs(120);
    // Stdin stays open and silent: the import must finish anyway.
    let child = spawn("imported/a", false);
    let output = wait_unblocked(child, limit);
    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("imported/a/license-report.md"), "{out}");
    assert!(out.contains("unreal_engine_content 4"), "{out}");
    assert!(out.contains("not legal advice"), "{out}");
    assert!(
        project
            .path()
            .join("imported/a/license-report.ron")
            .is_file()
    );
    // With the flag, anything but "yes" stops before anything is written.
    let mut child = spawn("imported/b", true);
    child.stdin.take().unwrap().write_all(b"no\n").unwrap();
    let output = wait_unblocked(child, limit);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("not acknowledged"),
        "{}",
        stderr(&output)
    );
    assert!(
        stdout(&output).contains("unreal_engine_content 4"),
        "{}",
        stdout(&output)
    );
    assert!(!project.path().join("imported/b").exists());
    // "yes" imports.
    let mut child = spawn("imported/c", true);
    child.stdin.take().unwrap().write_all(b"yes\n").unwrap();
    let output = wait_unblocked(child, limit);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        project
            .path()
            .join("imported/c/license-report.md")
            .is_file()
    );
}
