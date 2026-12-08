//! `concordia new` (M0 phase 0.7).

mod common;

use common::{run, stderr};
use concordia_reflect::TypeRegistry;
use serde_json::Value;

/// The built-in and render components (the template's camera, M16 16.8).
fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_render::register_types(&mut registry).unwrap();
    registry
}

#[test]
fn concordia_new_creates_project_skeleton() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["new", "game", "--name", "My Game"], dir.path());
    assert!(output.status.success(), "{}", stderr(&output));
    let root = dir.path().join("game");
    let manifest = std::fs::read_to_string(root.join("concordia.toml")).unwrap();
    assert!(
        manifest.contains("name = \"My Game\"")
            && manifest.contains("main = \"scenes/main.scene.ron\""),
        "{manifest}"
    );
    let scene = std::fs::read_to_string(root.join("scenes/main.scene.ron")).unwrap();
    assert_eq!(
        concordia_scene::format(&scene, &registry()).unwrap(),
        scene,
        "the main scene is canonical"
    );
    assert!(
        std::fs::read_to_string(root.join(".gitignore"))
            .unwrap()
            .lines()
            .any(|l| l == ".concordia/")
    );
    assert!(
        !root.join(".concordia/human-confirm.secret").exists(),
        "review fix S2: a real project never holds the test confirmation secret"
    );
    let mcp: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(".mcp.json")).unwrap()).unwrap();
    // Changed deliberately in M3 3.3 (refinement G7): it names `concordia` on PATH, not this
    // machine's binary, so the committed file is portable and holds no user path.
    assert_eq!(mcp["mcpServers"]["concordia"]["command"], "concordia");
}

#[test]
fn concordia_new_mcp_json_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(&["new", "g"], dir.path()).status.success());
    let mcp: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("g/.mcp.json")).unwrap())
            .unwrap();
    insta::assert_json_snapshot!(mcp);
}

#[test]
fn concordia_new_refuses_non_empty_dir_without_force() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("keep.txt"), "mine").unwrap();
    let output = run(&["new", "."], dir.path());
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("--force"), "{}", stderr(&output));
    assert!(!dir.path().join("concordia.toml").exists());
    assert!(run(&["new", ".", "--force"], dir.path()).status.success());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("keep.txt")).unwrap(),
        "mine",
        "other files are kept"
    );
}

/// Every file `concordia new` wrote under `root`, project-relative and sorted.
fn files(root: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => stack.push(path),
                false => out.push(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                ),
            }
        }
    }
    out.sort();
    out
}

#[test]
fn new_project_enables_modules_and_studio() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(&["new", "g"], dir.path()).status.success());
    let manifest = std::fs::read_to_string(dir.path().join("g/concordia.toml")).unwrap();
    for section in [
        "[physics]",
        "[nav]",
        "[assets]",
        "[anim]",
        "[rig]",
        "[audio]",
        "[ui]",
        "[render]",
        "[scripts]",
        "[replay]",
        "[fracture]",
        "[destruction]",
        "[cloth]",
        "[vfx]",
        "[studio]",
        "[input]\nmap = \"input/default.input.ron\"",
    ] {
        assert!(manifest.contains(section), "{section} missing:\n{manifest}");
    }
    // M11 11.11: the vfx table documents its setting as a comment, and the effect folders exist.
    assert!(manifest.contains("# max_catch_up_ticks = 4"), "{manifest}");
    for folder in ["modules", "shaders", "textures"] {
        assert!(
            dir.path().join("g/assets/vfx").join(folder).is_dir(),
            "{folder}"
        );
    }
    // M12 12.6b: rigs, clips and pose libraries have their folders.
    for folder in ["rigs", "clips", "poses"] {
        assert!(
            dir.path().join("g/assets/anim").join(folder).is_dir(),
            "{folder}"
        );
    }
    // The starter map: a click and a pointer ray, the names ClickToMove uses by default.
    let map = std::fs::read_to_string(dir.path().join("g/input/default.input.ron")).unwrap();
    let map = concordia_input::InputMap::parse(&map).unwrap();
    assert_eq!(map, concordia_input::InputMap::starter());
    let defaults = concordia_nav::ClickToMove::default();
    assert!(map.action(&defaults.click).is_some() && map.action(&defaults.pointer).is_some());
}

/// The manifest documents the shadow settings (M4 4.7) as comments, so the defaults stay in force
/// and the file still parses.
#[test]
fn new_project_documents_the_shadow_settings() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(&["new", "g"], dir.path()).status.success());
    let manifest = std::fs::read_to_string(dir.path().join("g/concordia.toml")).unwrap();
    for line in [
        "# shadows = \"csm\"",
        "# [render.vsm]",
        "# pool_pages = 4096",
        "# levels = 16",
        "# keep_frames = 60",
        "# cache = true",
        "# max_local_lights = 64",
        "# views = 2",
    ] {
        assert!(manifest.contains(line), "{line} missing:\n{manifest}");
    }
    let parsed: toml::Table = toml::from_str(&manifest).unwrap();
    assert!(
        parsed["render"].as_table().unwrap().is_empty(),
        "only comments"
    );
}

#[test]
fn new_project_writes_the_default_studio() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(&["new", "g"], dir.path()).status.success());
    let root = dir.path().join("g");
    let all = files(&root);
    let agents: Vec<&String> = all
        .iter()
        .filter(|f| f.starts_with("studio/agents/"))
        .collect();
    assert_eq!(agents.len(), 12, "{all:?}");
    assert!(all.contains(&"studio/team.toml".to_owned()), "{all:?}");
    assert!(all.contains(&"studio/tasks/.gitkeep".to_owned()), "{all:?}");
    let ignore = std::fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(
        ignore.lines().any(|l| l == ".claude/settings.local.json"),
        "{ignore}"
    );
}

#[test]
fn new_project_files_hold_no_user_paths() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(&["new", "g"], dir.path()).status.success());
    let root = dir.path().join("g");
    let home = std::env::var("HOME").unwrap_or_else(|_| "/Users/".into());
    for file in files(&root) {
        let text = std::fs::read_to_string(root.join(&file)).unwrap_or_default();
        assert!(
            !text.contains(&home) && !text.contains(&*root.to_string_lossy()),
            "{file} holds a user path"
        );
    }
}

#[test]
fn new_no_studio_skips_the_studio_files() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        run(&["new", "g", "--no-studio"], dir.path())
            .status
            .success()
    );
    assert!(!dir.path().join("g/studio").exists());
    let manifest = std::fs::read_to_string(dir.path().join("g/concordia.toml")).unwrap();
    assert!(
        !manifest.contains("[studio]") && manifest.contains("[render]"),
        "{manifest}"
    );
}

#[test]
fn new_minimal_has_no_modules() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(&["new", "g", "--minimal"], dir.path()).status.success());
    let manifest = std::fs::read_to_string(dir.path().join("g/concordia.toml")).unwrap();
    for section in [
        "[physics]",
        "[assets]",
        "[nav]",
        "[anim]",
        "[rig]",
        "[audio]",
        "[ui]",
        "[render]",
        "[scripts]",
        "[replay]",
        "[fracture]",
        "[destruction]",
        "[cloth]",
        "[vfx]",
        "[studio]",
        "[input]",
    ] {
        assert!(
            !manifest.contains(section),
            "{section} present:\n{manifest}"
        );
    }
    assert!(!dir.path().join("g/studio").exists());
}

/// M9 9.0b6 and 9.10 (P8): the template says what renders by default (TAA, virtual shadow maps,
/// Photon) and how to turn each off.
#[test]
fn new_project_template_names_the_defaults() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(&["new", "g"], dir.path()).status.success());
    let manifest = std::fs::read_to_string(dir.path().join("g/concordia.toml")).unwrap();
    for line in [
        "virtual shadow maps (vsm, the default)",
        "temporal anti-aliasing (own, the default)",
        "# temporal = \"off\"",
        "# shadows = \"csm\"",
        "Photon (photon, the default; M9)",
        "# gi = \"probes\"",
    ] {
        assert!(manifest.contains(line), "{line} missing:\n{manifest}");
    }
}

/// M16's gate item 6 (16.8, ADR-0345): a new project's main scene has a camera that blooms and
/// auto-exposes, and it renders with both (`render.stats` `post`). Skips without a GPU unless
/// `CONCORDIA_REQUIRE_GPU=1`.
#[test]
fn new_project_renders_with_bloom_and_auto_exposure() {
    use concordia_tests::scene_build::SceneBuilder;
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    assert!(
        run(&["new", "g", "--no-studio"], dir.path())
            .status
            .success()
    );
    let root = dir.path().join("g");
    let text = std::fs::read_to_string(root.join("scenes/main.scene.ron")).unwrap();
    let cameras =
        concordia_scene::read_components::<concordia_render::Camera>(&text, "Camera").unwrap();
    let [(_, camera)] = cameras.as_slice() else {
        panic!("the main scene has one camera:\n{text}");
    };
    assert!(camera.bloom.is_on(), "{camera:?}");
    assert!(camera.exposure.auto().is_some(), "{camera:?}");
    assert_eq!(
        (camera.bloom, camera.exposure),
        (
            concordia_render::Bloom::default(),
            concordia_render::Exposure::default()
        ),
        "the defaults"
    );
    let device = concordia_rhi_select::choose_from_env(Default::default())
        .is_ok_and(|b| concordia_rhi_select::probe(b).is_ok());
    if !device {
        assert!(
            !concordia_testkit::gpu_required(),
            "CONCORDIA_REQUIRE_GPU=1 but no device"
        );
        return;
    }
    let mut b = SceneBuilder::open(&root, "tool:m16-gate", "m16-gate").unwrap();
    b.call("scene.open", json!({"path": "scenes/main.scene.ron"}))
        .unwrap();
    b.screenshot(json!({"width": 96, "height": 54})).unwrap();
    let post = b.call("render.stats", json!({})).unwrap()["frame"]["post"].clone();
    assert_eq!(post["bloom"]["on"], true, "{post}");
    assert_eq!(post["exposure"]["mode"], "auto", "{post}");
    assert!(post["exposure"]["adapted_ev100"].is_f64(), "{post}");
}

/// The template camera stands above and behind the origin and looks at it (M16 16.8).
#[test]
fn new_project_camera_looks_at_the_scene() {
    use concordia_core::math::Vec3;
    use concordia_scene::builtin::Transform;
    let dir = tempfile::tempdir().unwrap();
    assert!(
        run(&["new", "g", "--no-studio"], dir.path())
            .status
            .success()
    );
    let text = std::fs::read_to_string(dir.path().join("g/scenes/main.scene.ron")).unwrap();
    let transforms = concordia_scene::read_components::<Transform>(&text, "Transform").unwrap();
    let [(_, transform)] = transforms.as_slice() else {
        panic!("one transform, the camera's:\n{text}");
    };
    assert_eq!(transform.translation, Vec3::new(0.0, 2.0, 6.0), "the eye");
    let forward = transform.rotation * Vec3::NEG_Z;
    let to_origin = (-transform.translation).normalize();
    assert!(
        forward.dot(to_origin) > 0.999,
        "looks at the origin: {forward} vs {to_origin}"
    );
}

/// The `concordia.obj` lock entry of the project at `root`, and its plugin folder's hash now.
fn obj_lock(
    root: &std::path::Path,
) -> (concordia_evolve::LockEntry, concordia_evolve::ContentHash) {
    first_party_lock(root, "concordia.obj")
}

/// First-party plugin `id`'s lock entry in the project at `root`, and its folder's hash now.
fn first_party_lock(
    root: &std::path::Path,
    id: &str,
) -> (concordia_evolve::LockEntry, concordia_evolve::ContentHash) {
    let lock = std::fs::read_to_string(root.join(concordia_evolve::EVOLVE_LOCK)).unwrap();
    let lock = concordia_evolve::Lockfile::parse(&lock).unwrap();
    let plugin = concordia_evolve::PluginId::new(id).unwrap();
    let entry = lock
        .get(&plugin)
        .cloned()
        .unwrap_or_else(|| panic!("{id} is locked"));
    let hash = concordia_evolve::content_hash(&root.join("plugins").join(id)).unwrap();
    (entry, hash)
}

#[test]
fn concordia_new_enables_the_obj_plugin_with_a_pinned_hash() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(&["new", "a"], dir.path()).status.success());
    assert!(run(&["new", "b"], dir.path()).status.success());
    let root = dir.path().join("a");
    let manifest = std::fs::read_to_string(root.join("concordia.toml")).unwrap();
    let plugins = concordia_evolve::plugins_section(&manifest).unwrap();
    let id = concordia_evolve::PluginId::new("concordia.obj").unwrap();
    let entry = &plugins[&id];
    assert!(entry.enabled, "{manifest}");
    assert_eq!(
        entry.source,
        concordia_evolve::PluginSource::Path("plugins/concordia.obj".into())
    );
    let shipped = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../concordia-plugin-obj/evolve.toml"),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("plugins/concordia.obj/evolve.toml")).unwrap(),
        shipped,
        "the plugin's own manifest, as built into the engine"
    );
    let (locked, hash) = obj_lock(&root);
    assert_eq!(locked.hash, hash, "the lock pins the folder's hash");
    assert_eq!(
        hash,
        concordia_evolve::manifest_folder_hash(&shipped),
        "pinned: the hash of the engine's own manifest, alone in its folder"
    );
    assert_eq!(
        obj_lock(&dir.path().join("b")).0.hash,
        hash,
        "every project from this engine pins the same hash"
    );
    let check = run(&["plugin", "check"], &root);
    assert!(check.status.success(), "{}", stderr(&check));

    assert!(run(&["new", "m", "--minimal"], dir.path()).status.success());
    let minimal = std::fs::read_to_string(dir.path().join("m/concordia.toml")).unwrap();
    assert!(
        !minimal.contains("[plugins]"),
        "no assets, no OBJ plugin:\n{minimal}"
    );
    assert!(
        !dir.path()
            .join("m")
            .join(concordia_evolve::EVOLVE_LOCK)
            .exists()
    );
}

#[test]
fn concordia_new_records_first_party_approval_as_engine() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(&["new", "g"], dir.path()).status.success());
    let root = dir.path().join("g");
    let (locked, hash) = obj_lock(&root);
    let approval = locked.approved.as_ref().expect("approved at creation");
    assert_eq!(
        approval.by,
        concordia_evolve::FIRST_PARTY_APPROVER,
        "the engine, not a human"
    );
    assert_eq!(approval.hash, hash);
    assert_eq!(approval.library_hash, None, "linked: there is no library");
    let list = run(&["plugin", "list", "--json"], &root);
    assert!(list.status.success(), "{}", stderr(&list));
    let rows: Value = serde_json::from_slice(&list.stdout).unwrap();
    let row = rows["plugins"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["id"] == "concordia.obj"))
        .unwrap_or_else(|| panic!("{rows}"));
    assert_eq!(row["approval"], "approved", "{row}");
}

#[test]
fn concordia_new_enables_sfx_with_a_pinned_hash() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(&["new", "a"], dir.path()).status.success());
    assert!(run(&["new", "b"], dir.path()).status.success());
    let root = dir.path().join("a");
    let manifest = std::fs::read_to_string(root.join("concordia.toml")).unwrap();
    assert!(
        manifest.contains("\n[gen]\n"),
        "the provider has a [gen] to serve:\n{manifest}"
    );
    let plugins = concordia_evolve::plugins_section(&manifest).unwrap();
    let id = concordia_evolve::PluginId::new("concordia.sfx").unwrap();
    let entry = plugins
        .get(&id)
        .unwrap_or_else(|| panic!("concordia.sfx in [plugins]:\n{manifest}"));
    assert!(entry.enabled, "{manifest}");
    assert_eq!(
        entry.source,
        concordia_evolve::PluginSource::Path("plugins/concordia.sfx".into())
    );
    let shipped = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../concordia-plugin-sfx/evolve.toml"),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("plugins/concordia.sfx/evolve.toml")).unwrap(),
        shipped,
        "the plugin's own manifest, as built into the engine"
    );
    let (locked, hash) = first_party_lock(&root, "concordia.sfx");
    assert_eq!(locked.hash, hash, "the lock pins the folder's hash");
    assert_eq!(
        hash,
        concordia_evolve::manifest_folder_hash(&shipped),
        "pinned: the hash of the engine's own manifest, alone in its folder"
    );
    assert_eq!(
        first_party_lock(&dir.path().join("b"), "concordia.sfx")
            .0
            .hash,
        hash,
        "every project from this engine pins the same hash"
    );
    let approval = locked.approved.as_ref().expect("approved at creation");
    assert_eq!(approval.by, concordia_evolve::FIRST_PARTY_APPROVER);
    assert_eq!(approval.library_hash, None, "linked: there is no library");
    let check = run(&["plugin", "check"], &root);
    assert!(check.status.success(), "{}", stderr(&check));
    let list = run(&["plugin", "list", "--json"], &root);
    assert!(list.status.success(), "{}", stderr(&list));
    let rows: Value = serde_json::from_slice(&list.stdout).unwrap();
    let row = rows["plugins"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["id"] == "concordia.sfx"))
        .unwrap_or_else(|| panic!("{rows}"));
    assert_eq!(row["approval"], "approved", "{row}");
}
