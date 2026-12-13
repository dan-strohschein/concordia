//! M21 21.42 acceptance through `import.run`: `concordia.toml`'s `[import.godot]
//! always_import` folder is imported whole though nothing names it, and a 5.1 WAV imports
//! folded to stereo, reported Approximated with nothing Blocked.

use std::io::Cursor;

use concordia_api::Engine;
use concordia_app::Project;
use serde_json::json;

const ACTOR: &str = "agent:test";
const DEST: &str = "imported/ui";

/// A 2 × 2 PNG.
fn png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255; 16])
        .unwrap();
    out
}

/// A short 5.1 WAV (front left only).
fn surround_wav() -> Vec<u8> {
    let spec = hound::WavSpec {
        channels: 6,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut bytes = Cursor::new(Vec::new());
    let mut w = hound::WavWriter::new(&mut bytes, spec).unwrap();
    for _ in 0..480 {
        for c in 0..6 {
            w.write_sample(if c == 0 { 8192i16 } else { 0 }).unwrap();
        }
    }
    w.finalize().unwrap();
    bytes.into_inner()
}

#[test]
fn always_import_folders_and_surround_sounds_import_through_the_api() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(
        project.path().join("concordia.toml"),
        "[assets]\n\n[import.godot]\nalways_import = [\"res://ui/panels\"]\n",
    )
    .unwrap();
    let godot = tempfile::tempdir().unwrap();
    let root = godot.path();
    std::fs::write(
        root.join("project.godot"),
        "config_version=5\n\n[application]\n\nconfig/name=\"Panels\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("ui/panels/deep")).unwrap();
    std::fs::create_dir_all(root.join("sfx")).unwrap();
    std::fs::write(root.join("ui/panels/corner.png"), png()).unwrap();
    std::fs::write(root.join("ui/panels/deep/edge.png"), png()).unwrap();
    std::fs::write(root.join("ui/stray.png"), png()).unwrap();
    std::fs::write(root.join("sfx/rain.wav"), surround_wav()).unwrap();

    let loaded = Project::load(project.path()).unwrap();
    let mut engine = Engine::new(loaded.engine_config().unwrap()).unwrap();
    let session = engine.open_session();
    engine
        .call(
            session,
            "scene.new",
            json!({"path": "scenes/start.scene.ron", "name": "Start", "actor": ACTOR}),
        )
        .unwrap();
    let source = root.to_string_lossy().into_owned();
    let run = engine
        .call(
            session,
            "import.run",
            json!({"format": "godot", "source": source, "dest": DEST, "actor": ACTOR}),
        )
        .unwrap();
    assert_eq!(run["entries"]["blocked"], 0, "{run}");
    let out = project.path().join(DEST).join("assets");
    for rel in [
        "ui/panels/corner.png",
        "ui/panels/deep/edge.png",
        "sfx/rain.wav",
    ] {
        assert!(out.join(rel).is_file(), "{rel} imported");
        assert!(
            out.join(format!("{rel}.import.ron")).is_file(),
            "{rel} has its sidecar"
        );
    }
    assert!(!out.join("ui/stray.png").exists(), "nothing names it");
    let report =
        std::fs::read_to_string(project.path().join(DEST).join("import-report.ron")).unwrap();
    assert!(report.contains("referenced_asset"), "{report}");
    assert!(report.contains("6 channels (5.1)"), "{report}");

    let bad = tempfile::tempdir().unwrap();
    std::fs::write(
        bad.path().join("concordia.toml"),
        "[assets]\n\n[import.godot]\nalways_import = [\"res://\"]\n",
    )
    .unwrap();
    let loaded = Project::load(bad.path()).unwrap();
    let mut engine = Engine::new(loaded.engine_config().unwrap()).unwrap();
    let session = engine.open_session();
    let err = engine
        .call(
            session,
            "import.scan",
            json!({"format": "godot", "source": source, "dest": DEST}),
        )
        .unwrap_err();
    assert!(err.message.contains("always_import"), "{err:?}");
}
