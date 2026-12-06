//! `concordia fmt` (M0 phase 0.7).

mod common;

use common::{run, stderr, stdout};

const MESSY: &str = r#"Scene(id: "0193a1c2-7e40-7000-8000-000000000001", format: 1, name: "S",
  entities: [Entity(components: {"Name": "A"}, id: "0193a1c2-7e40-7000-8000-000000000002")])"#;

#[test]
fn fmt_check_fails_on_noncanonical_and_fix_rewrites() {
    let dir = tempfile::tempdir().unwrap();
    let scenes = dir.path().join("scenes");
    std::fs::create_dir_all(&scenes).unwrap();
    std::fs::write(scenes.join("messy.scene.ron"), MESSY).unwrap();
    std::fs::create_dir_all(dir.path().join(".concordia")).unwrap();
    std::fs::write(
        dir.path().join(".concordia/ignored.scene.ron"),
        "not even ron",
    )
    .unwrap();

    let check = run(&["fmt", "--check"], dir.path());
    assert_eq!(check.status.code(), Some(1));
    assert!(
        stdout(&check).contains("messy.scene.ron"),
        "{}",
        stdout(&check)
    );

    let fix = run(&["fmt"], dir.path());
    assert!(
        fix.status.success(),
        "{}",
        String::from_utf8_lossy(&fix.stderr)
    );
    let text = std::fs::read_to_string(scenes.join("messy.scene.ron")).unwrap();
    assert!(text.starts_with("// Concordia scene, format 1."));
    assert!(
        run(&["fmt", "--check", "scenes"], dir.path())
            .status
            .success()
    );
}

#[test]
fn fmt_reports_parse_errors_with_position() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("bad.scene.ron"),
        "Scene(format: 1,\n  id: @)",
    )
    .unwrap();
    let output = run(&["fmt", "--check"], dir.path());
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("bad.scene.ron: line 2, col 7"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fmt_knows_the_project_module_components() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("concordia.toml"),
        "[physics]\ngravity = [0.0, -9.81, 0.0]\n",
    )
    .unwrap();
    let scene = r#"Scene(id: "0193a1c2-7e40-7000-8000-000000000001", format: 1, name: "P", entities: [
        Entity(id: "0193a1c2-7e40-7000-8000-000000000002", components: {"RigidBody": (kind: Static), "Collider": (shape: Sphere(radius: 1.0))}),
    ])"#;
    std::fs::write(dir.path().join("p.scene.ron"), scene).unwrap();
    let output = run(
        &[
            "fmt",
            "--project",
            dir.path().to_str().unwrap(),
            dir.path().to_str().unwrap(),
        ],
        dir.path(),
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let canonical = std::fs::read_to_string(dir.path().join("p.scene.ron")).unwrap();
    assert!(canonical.contains("\"RigidBody\": ("), "{canonical}");
}

const PHYSICS_SCENE: &str = r#"Scene(id: "0193a1c2-7e40-7000-8000-000000000001", format: 1, name: "P", entities: [
    Entity(id: "0193a1c2-7e40-7000-8000-000000000002", components: {"Collider": (shape: Sphere(radius: 1.0))}),
])"#;

#[test]
fn fmt_infers_project_from_nearest_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    std::fs::create_dir_all(game.join("scenes")).unwrap();
    std::fs::write(
        game.join("concordia.toml"),
        "[physics]\ngravity = [0.0, -9.81, 0.0]\n",
    )
    .unwrap();
    std::fs::write(game.join("scenes/p.scene.ron"), PHYSICS_SCENE).unwrap();
    // Run from the parent, which has no manifest and no --project.
    let output = run(&["fmt", "game/scenes"], dir.path());
    assert!(output.status.success(), "{}", stderr(&output));
    let canonical = std::fs::read_to_string(game.join("scenes/p.scene.ron")).unwrap();
    assert!(canonical.contains("\"Collider\": ("), "{canonical}");
}

#[test]
fn fmt_reports_unknown_component_with_project_hint() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("p.scene.ron"), PHYSICS_SCENE).unwrap();
    let output = run(&["fmt", "--check"], dir.path());
    assert_eq!(output.status.code(), Some(2));
    let err = stderr(&output);
    assert!(err.contains("Collider"), "{err}");
    assert!(err.contains("no concordia.toml"), "{err}");
}

const CAMERA_SCENE: &str = r#"Scene(id: "0193a1c2-7e40-7000-8000-000000000001", format: 1, name: "C", entities: [
    Entity(id: "0193a1c2-7e40-7000-8000-000000000002", components: {"Name": "Camera", "Camera": (exposure_ev100: 7.5, bloom: (threshold: 2.0))}),
    Entity(id: "0193a1c2-7e40-7000-8000-000000000003", components: {"Name": "Other"}),
])"#;

/// M16 16.8 (ADR-0345): `concordia fmt --pin-post-off` writes bloom off and Manual exposure
/// into every camera of the files it is given (keeping the rest of each camera), canonically;
/// a second run changes nothing, and files it isn't given aren't pinned.
#[test]
fn fmt_pin_post_off_pins_every_camera_and_is_idempotent() {
    use concordia_render::{Camera, ExposureMode};
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n[render]\n").unwrap();
    std::fs::write(dir.path().join("pinned.scene.ron"), CAMERA_SCENE).unwrap();
    std::fs::write(dir.path().join("showcase.scene.ron"), CAMERA_SCENE).unwrap();
    let pin = || run(&["fmt", "--pin-post-off", "pinned.scene.ron"], dir.path());
    let output = pin();
    assert!(output.status.success(), "{}", stderr(&output));
    let text = std::fs::read_to_string(dir.path().join("pinned.scene.ron")).unwrap();
    let cameras = concordia_scene::read_components::<Camera>(&text, "Camera").unwrap();
    let [(_, camera)] = cameras.as_slice() else {
        panic!("one camera:\n{text}");
    };
    assert_eq!(camera.bloom.intensity, 0.0, "{text}");
    assert_eq!(camera.bloom.threshold, 2.0, "the rest of bloom is kept");
    assert_eq!(camera.exposure.mode, ExposureMode::Manual, "{text}");
    assert_eq!(camera.exposure.compensation, 0.0);
    assert_eq!(camera.exposure_ev100, 7.5, "the rest of the camera is kept");
    assert!(
        text.contains("mode: Manual"),
        "written out, not left to the default:\n{text}"
    );
    assert!(
        stdout(&output).contains("pinned.scene.ron"),
        "{}",
        stdout(&output)
    );

    let again = pin();
    assert!(again.status.success(), "{}", stderr(&again));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("pinned.scene.ron")).unwrap(),
        text,
        "idempotent"
    );
    assert!(
        stdout(&again).is_empty(),
        "nothing changed: {}",
        stdout(&again)
    );
    assert!(
        run(&["fmt", "--check", "pinned.scene.ron"], dir.path())
            .status
            .success(),
        "the pinned file is canonical"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("showcase.scene.ron")).unwrap(),
        CAMERA_SCENE,
        "a file not named isn't touched"
    );
}

/// `--pin-post-off` with `--check` reports a camera left to the defaults without writing.
#[test]
fn fmt_pin_post_off_check_reports_unpinned_cameras() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n[render]\n").unwrap();
    std::fs::write(dir.path().join("c.scene.ron"), CAMERA_SCENE).unwrap();
    let check = run(
        &["fmt", "--check", "--pin-post-off", "c.scene.ron"],
        dir.path(),
    );
    assert_eq!(check.status.code(), Some(1), "{}", stderr(&check));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("c.scene.ron")).unwrap(),
        CAMERA_SCENE
    );
}

const CAMERA_PREFAB: &str = r#"Prefab(id: "0193a1c2-7e40-7000-8000-000000000010", format: 1, name: "Rig", root: "0193a1c2-7e40-7000-8000-000000000011", entities: [
    Entity(id: "0193a1c2-7e40-7000-8000-000000000011", components: {"Name": "Camera", "Camera": (exposure_ev100: 7.5)}),
])"#;

/// `--pin-post-off` pins a prefab's cameras as it does a scene's.
#[test]
fn fmt_pin_post_off_pins_a_prefabs_camera() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n[render]\n").unwrap();
    std::fs::write(dir.path().join("rig.prefab.ron"), CAMERA_PREFAB).unwrap();
    let output = run(&["fmt", "--pin-post-off", "rig.prefab.ron"], dir.path());
    assert!(output.status.success(), "{}", stderr(&output));
    let text = std::fs::read_to_string(dir.path().join("rig.prefab.ron")).unwrap();
    assert!(text.contains("Prefab("), "still a prefab:\n{text}");
    assert!(text.contains("mode: Manual"), "exposure pinned:\n{text}");
    assert!(text.contains("intensity: 0.0"), "bloom pinned:\n{text}");
}

/// A canonical scene holding a component of plugin `acme.hello`, which isn't loaded.
const PLUGIN_SCENE: &str = r#"// Concordia scene, format 1. Canonical form: `concordia fmt` rewrites this file.
Scene(
    format: 1,
    id: "0193a1c2-7e40-7000-8000-0000000000c0",
    name: "Plugins",
    entities: [
        Entity(
            id: "0193a1c2-7e40-7000-8000-0000000000c1",
            components: {
                "Name": "Turret",
                "acme.hello.Spinner": (
                    rate: 1.0e-7,
                    target: None,
                ),
            },
        ),
    ],
)
"#;

#[test]
fn fmt_keeps_opaque_components_byte_identical() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("concordia.toml"),
        "[project]\nname = \"p\"\n\n[plugins]\n\"acme.hello\" = { path = \"plugins/hello\", enabled = false }\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    let scene = dir.path().join("scenes/p.scene.ron");
    std::fs::write(&scene, PLUGIN_SCENE).unwrap();
    let check = run(&["fmt", "--check"], dir.path());
    assert!(
        check.status.success(),
        "{}{}",
        stdout(&check),
        stderr(&check)
    );
    let fix = run(&["fmt"], dir.path());
    assert!(fix.status.success(), "{}", stderr(&fix));
    assert_eq!(std::fs::read_to_string(&scene).unwrap(), PLUGIN_SCENE);
}

/// A prefab with plugin components (6.5a's fixture), read with the project's known plugins.
const PLUGIN_PREFAB: &str =
    include_str!("../../concordia-scene/tests/fixtures/opaque/plugins.prefab.ron");

#[test]
fn fmt_keeps_opaque_prefab_components_byte_identical() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("concordia.toml"),
        "[project]\nname = \"p\"\n\n[plugins]\n\"acme.hello\" = { path = \"plugins/hello\", enabled = false }\n",
    )
    .unwrap();
    let prefab = dir.path().join("kit.prefab.ron");
    std::fs::write(&prefab, PLUGIN_PREFAB).unwrap();
    let check = run(&["fmt", "--check", "kit.prefab.ron"], dir.path());
    assert!(
        check.status.success(),
        "{}{}",
        stdout(&check),
        stderr(&check)
    );
    let fix = run(&["fmt", "kit.prefab.ron"], dir.path());
    assert!(fix.status.success(), "{}", stderr(&fix));
    assert_eq!(std::fs::read_to_string(&prefab).unwrap(), PLUGIN_PREFAB);
}
