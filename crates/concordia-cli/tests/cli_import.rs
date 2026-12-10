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
    // Since M21 21.3 the effects are Blocked entries naming the module; the rest imports.
    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(!out.contains(" 0 blocked"), "{out}");
    let report =
        std::fs::read_to_string(project.path().join("imported/sample/import-report.ron")).unwrap();
    assert!(
        report.contains("need the `[vfx]` module") && report.contains("concordia.toml"),
        "{report}"
    );
    assert!(
        project
            .path()
            .join("imported/sample/scenes/grove.scene.ron")
            .is_file(),
        "the scenes still import"
    );
}

/// M21 21.3: a model that reads but fails to import (its buffer is gone) is a `Blocked` entry
/// naming it and the error; everything else imports, and the report is written.
#[test]
fn godot_corrupt_asset_is_blocked_and_the_rest_imports() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
    let source = tempfile::tempdir().unwrap();
    copy_tree(&godot_fixture("external_gltf"), source.path());
    std::fs::create_dir_all(source.path().join("broken")).unwrap();
    let model = std::fs::read_to_string(source.path().join("models/tri.gltf")).unwrap();
    std::fs::write(
        source.path().join("broken/bad.gltf"),
        model.replace("tri%2Bdata.bin", "gone.bin"),
    )
    .unwrap();
    std::fs::write(
        source.path().join("scenes/bad.tscn"),
        "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://broken/bad.gltf\" id=\"1_bad\"]\n\n[node name=\"Bad\" type=\"Node3D\"]\n\n[node name=\"Model\" parent=\".\" instance=ExtResource(\"1_bad\")]\n",
    )
    .unwrap();
    let output = import_godot(project.path(), source.path(), "imported/ext");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains(" 1 blocked"),
        "{}",
        stdout(&output)
    );
    let dest = project.path().join("imported/ext");
    let report = std::fs::read_to_string(dest.join("import-report.ron")).unwrap();
    assert!(
        report.contains("Blocked")
            && report.contains("feature: \"import\"")
            && report.contains("broken/bad.gltf")
            && report.contains("gone.bin"),
        "{report}"
    );
    assert!(!dest.join("assets/broken/bad.gltf").exists());
    assert!(dest.join("assets/models/tri.gltf.import.ron").is_file());
    assert!(dest.join("scenes/main.scene.ron").is_file());
}

/// Copies the folder `from` into `to`, recursively.
fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        match entry.path().is_dir() {
            true => {
                std::fs::create_dir_all(&target).unwrap();
                copy_tree(&entry.path(), &target);
            }
            false => {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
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
    for answer in ["no\n", "", "\n", "y\n", "yes please\n"] {
        let mut child = spawn("imported/b", true);
        child
            .stdin
            .take()
            .unwrap()
            .write_all(answer.as_bytes())
            .unwrap();
        let output = wait_unblocked(child, limit);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{answer:?}: {}",
            stderr(&output)
        );
        assert!(
            stderr(&output).contains("not acknowledged"),
            "{answer:?}: {}",
            stderr(&output)
        );
        assert!(
            stdout(&output).contains("unreal_engine_content 4"),
            "{}",
            stdout(&output)
        );
        assert!(!project.path().join("imported/b").exists(), "{answer:?}");
    }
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

/// M5 5.13: `--scan-fab-cache` and `--fab-cache` reach `import.licenses` and `import.run`; the
/// cache path alone is refused (the scan is opt-in).
#[test]
fn fab_cache_flags_reach_the_import() {
    use std::io::Write as _;
    use std::process::Stdio;
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
    // A synthetic cache of our own bytes whose package path matches the sample's crate.
    let cache = tempfile::tempdir().unwrap();
    let uasset = cache
        .path()
        .join("SyntheticPack/data/Content/Meshes/SM_Crate.uasset");
    std::fs::create_dir_all(uasset.parent().unwrap()).unwrap();
    std::fs::write(&uasset, "synthetic fixture bytes\n").unwrap();
    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/unreal/sample.ixbundle");
    let project_arg = project.path().to_string_lossy().into_owned();
    let cache_arg = cache.path().to_string_lossy().into_owned();
    let args = |dest: &str, extra: &[&str]| -> Vec<String> {
        let base = ["import", "unreal", sample.to_str().unwrap(), "--dest", dest];
        let tail = ["--project", project_arg.as_str()];
        base.iter()
            .chain(tail.iter())
            .chain(extra.iter())
            .map(|s| (*s).to_owned())
            .collect()
    };
    let import = |dest: &str, extra: &[&str]| {
        let a = args(dest, extra);
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        run(&a, project.path())
    };
    let report = |dest: &str| {
        std::fs::read_to_string(project.path().join(dest).join("license-report.ron")).unwrap()
    };
    // Opted in: the crate's cache match is in the written report.
    let output = import(
        "imported/scan",
        &["--scan-fab-cache", "--fab-cache", &cache_arg],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        report("imported/scan").contains("CacheMatch"),
        "{}",
        report("imported/scan")
    );
    // Not opted in: no cache evidence.
    let output = import("imported/plain", &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!report("imported/plain").contains("CacheMatch"));
    // The path without the flag is refused, and nothing is written.
    let output = import("imported/refused", &["--fab-cache", &cache_arg]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("scan_fab_cache"),
        "{}",
        stderr(&output)
    );
    assert!(
        !project
            .path()
            .join("imported/refused/license-report.ron")
            .exists()
    );
    // The acknowledgement shows the opted-in report before importing.
    let a = args(
        "imported/ack",
        &[
            "--require-license-ack",
            "--scan-fab-cache",
            "--fab-cache",
            &cache_arg,
        ],
    );
    let mut child = common::concordia()
        .args(&a)
        .current_dir(project.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"yes\n").unwrap();
    let output = wait_unblocked(child, std::time::Duration::from_secs(120));
    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    let shown = out.lines().next().unwrap_or_default();
    assert!(
        shown.contains("fab_or_marketplace 2"),
        "the cache match is shown: {out}"
    );
}

#[test]
fn import_help_names_the_project_formats_and_file_kinds() {
    let dir = tempfile::tempdir().unwrap();
    for args in [&["--help"][..], &["import", "--help"][..]] {
        let output = run(args, dir.path());
        assert!(output.status.success(), "{}", stderr(&output));
        let help = stdout(&output);
        let line = help
            .lines()
            .find(|l| l.contains("Import "))
            .unwrap_or_else(|| panic!("no import line in {args:?}:\n{help}"));
        for word in ["godot", "unreal", "interchange", "models", "audio"] {
            assert!(
                line.contains(word),
                "{args:?}: {word} missing from {line:?}"
            );
        }
    }
}

/// `concordia import godot <source>` into `project` under `dest` (M21 regressions).
fn import_godot(
    project: &std::path::Path,
    source: &std::path::Path,
    dest: &str,
) -> std::process::Output {
    run(
        &[
            "import",
            "godot",
            source.to_str().unwrap(),
            "--dest",
            dest,
            "--project",
            project.to_str().unwrap(),
        ],
        project,
    )
}

/// A fixture Godot project under `tests/fixtures/godot/`.
fn godot_fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/godot")
        .join(name)
}

/// M21 21.1: a text `.gltf` whose buffer (a percent-encoded name) and texture (in `../textures/`)
/// are separate files imports whole; both are copied beside the model, and re-importing over the
/// committed files changes nothing.
#[test]
fn godot_gltf_with_external_buffer_and_texture_imports() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
    let source = godot_fixture("external_gltf");
    let output = import_godot(project.path(), &source, "imported/ext");
    assert!(output.status.success(), "{}", stderr(&output));
    let assets = project.path().join("imported/ext/assets");
    for file in [
        "models/tri.gltf",
        "models/tri.gltf.import.ron",
        "models/tri+data.bin",
        "textures/tri.png",
    ] {
        assert!(assets.join(file).is_file(), "{file}\n{}", stdout(&output));
    }
    assert!(
        !project.path().join(".concordia/import-staging").exists(),
        "staging is cleaned up"
    );
    let sidecar = std::fs::read_to_string(assets.join("models/tri.gltf.import.ron")).unwrap();
    assert!(sidecar.contains("texture/tri"), "{sidecar}");
    let again = import_godot(project.path(), &source, "imported/ext");
    assert!(again.status.success(), "{}", stderr(&again));
    assert!(
        stdout(&again).contains("0 files written"),
        "{}",
        stdout(&again)
    );
}

/// M21 21.2: a vendored project's `project.godot` folder and a `.gdignore` folder are left out
/// (one `Info` entry each), and two scenes that map to one output path are one `Blocked` entry
/// naming both instead of aborting the import.
#[test]
fn godot_nested_project_and_gdignore_folder_are_skipped() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
    let output = import_godot(
        project.path(),
        &godot_fixture("nested_project"),
        "imported/nested",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let dest = project.path().join("imported/nested");
    assert!(dest.join("scenes/Main.scene.ron").is_file());
    assert!(dest.join("scenes/x-2.scene.ron").is_file());
    let scenes = std::fs::read_dir(dest.join("scenes")).unwrap().count();
    assert_eq!(
        scenes, 2,
        "the nested project's main and the clash aren't written"
    );
    let report = std::fs::read_to_string(dest.join("import-report.ron")).unwrap();
    for needle in [
        "res://addons/lib/test/project/",
        "nested_project",
        "res://art/source/",
        "gdignore",
        "output_path",
        "godot:res://levels/a/x.tscn",
        "godot:res://levels/c/x-1.tscn",
    ] {
        assert!(report.contains(needle), "{needle} in\n{report}");
    }
    assert!(!report.contains("sketch.tscn"), "{report}");
    assert_eq!(report.matches("nested_project").count(), 1, "{report}");
    assert!(stdout(&output).contains(" 2 scenes"), "{}", stdout(&output));
}

/// M21 cleanup of 21.1: an instanced `.obj` imports with its `.mtl` and the texture the `.mtl`
/// names (in `../textures/`) copied beside it; re-importing changes nothing.
#[test]
fn godot_obj_with_mtl_and_texture_imports() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
    let source = godot_fixture("external_obj");
    let output = import_godot(project.path(), &source, "imported/obj");
    assert!(output.status.success(), "{}", stderr(&output));
    let dest = project.path().join("imported/obj");
    for file in [
        "assets/models/box.obj",
        "assets/models/box.obj.import.ron",
        "assets/models/box.mtl",
        "assets/textures/box.png",
    ] {
        assert!(dest.join(file).is_file(), "{file}\n{}", stdout(&output));
    }
    let sidecar = std::fs::read_to_string(dest.join("assets/models/box.obj.import.ron")).unwrap();
    assert!(sidecar.contains("texture/box"), "{sidecar}");
    let scene = std::fs::read_to_string(dest.join("scenes/main.scene.ron")).unwrap();
    assert!(scene.contains("mesh/Box/0"), "{scene}");
    assert!(
        stdout(&output).contains(" 0 blocked"),
        "{}",
        stdout(&output)
    );
    let again = import_godot(project.path(), &source, "imported/obj");
    assert!(again.status.success(), "{}", stderr(&again));
    assert!(
        stdout(&again).contains("0 files written"),
        "{}",
        stdout(&again)
    );
}

/// M21 cleanup of 21.3: each `Blocked` entry is printed under the summary line, with where it
/// is and why.
#[test]
fn godot_blocked_entries_are_printed_with_their_source_and_reason() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
    let output = import_godot(
        project.path(),
        &godot_fixture("nested_project"),
        "imported/nested",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains(" 1 blocked)"), "the summary line stays: {out}");
    let blocked: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with("  blocked: "))
        .collect();
    let [line] = blocked.as_slice() else {
        panic!("one Blocked line: {out}")
    };
    for needle in [
        "imported/nested/scenes/x-1.scene.ron",
        "godot:res://levels/a/x.tscn",
        "godot:res://levels/c/x-1.tscn",
        "none of them is written",
    ] {
        assert!(line.contains(needle), "{needle} in {line}");
    }
    let clean = import_godot(
        project.path(),
        &godot_fixture("external_gltf"),
        "imported/ext",
    );
    assert!(
        !stdout(&clean).contains("blocked:"),
        "nothing listed without Blocked entries: {}",
        stdout(&clean)
    );
}
