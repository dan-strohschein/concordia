//! Project manifests and the default engine modules (M1 phase 1.1).

use std::path::Path;

use concordia_app::{AppError, Project};

fn examples() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples"))
}

fn project_with(manifest: &str) -> (tempfile::TempDir, Result<Project, AppError>) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), manifest).unwrap();
    let project = Project::load(dir.path());
    (dir, project)
}

#[test]
fn m0_sandbox_manifest_still_loads() {
    let project = Project::load(&examples().join("m0-sandbox")).unwrap();
    assert_eq!(project.manifest.project.name, "m0-sandbox");
    assert_eq!(project.manifest.window.title, "Concordia");
    assert!(project.manifest.input.map.is_none());
}

#[test]
fn m1_example_manifest_has_window_and_input_map() {
    let project = Project::load(&examples().join("m1-physics-stack")).unwrap();
    assert_eq!(project.manifest.window.width.get(), 1280);
    assert_eq!(project.input_map().unwrap().action_names().count(), 5);
}

#[test]
fn project_manifest_rejects_unknown_keys() {
    let (_dir, project) = project_with("[project]\nname = \"x\"\nnmae = \"y\"\n");
    let err = project.unwrap_err();
    assert!(matches!(err, AppError::Manifest { .. }), "{err}");
    assert!(err.to_string().contains("nmae"), "{err}");
}

#[test]
fn missing_manifest_means_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let project = Project::load(dir.path()).unwrap();
    assert_eq!(project.manifest.project.name, "");
    assert_eq!(project.input_map().unwrap().action_names().count(), 0);
}

#[test]
fn input_map_path_must_stay_inside_the_project() {
    let (_dir, project) = project_with("[input]\nmap = \"../elsewhere.input.ron\"\n");
    let err = project.unwrap_err();
    assert!(err.to_string().contains("inside the project"), "{err}");
}

#[test]
fn broken_input_map_is_reported_with_its_path() {
    let (dir, project) = project_with("[input]\nmap = \"bad.input.ron\"\n");
    std::fs::write(dir.path().join("bad.input.ron"), "InputMap(actions: 3)").unwrap();
    let err = project.unwrap().input_map().unwrap_err();
    assert!(err.to_string().contains("bad.input.ron"), "{err}");
}

#[test]
fn m1_example_modules_follow_core_in_manifest_order() {
    let project = Project::load(&examples().join("m1-physics-stack")).unwrap();
    let names: Vec<&str> = project
        .modules()
        .unwrap()
        .iter()
        .map(|m| m.name())
        .collect();
    assert_eq!(
        names,
        [
            "input",
            "physics",
            "assets",
            "import",
            "translate",
            "package",
            "vfx",
            "ui",
            "render",
            // Applies the play world's user settings to the renderer (M21 21.33).
            "settings",
            "pathtrace",
            "scripts"
        ]
    );
    assert_eq!(
        project.manifest.physics.as_ref().unwrap().gravity,
        [0.0, -9.81, 0.0]
    );
}

#[test]
fn m1_stack_scene_settles_in_a_headless_engine() {
    use concordia_api::{Engine, EngineConfig, WorldSel};
    use serde_json::json;

    let root = examples().join("m1-physics-stack");
    let project = Project::load(&root).unwrap();
    let mut config = EngineConfig::new(&root);
    config.modules = project.modules().unwrap();
    config.threads = std::num::NonZeroUsize::MIN;
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let main = project.manifest.scene.main.clone().unwrap();
    engine
        .call(session, "scene.open", json!({ "path": main }))
        .unwrap();
    engine
        .call(session, "sim.step", json!({"ticks": 180}))
        .unwrap();
    let play = engine.world(WorldSel::play).unwrap();
    let moving: Vec<f32> = play
        .entity_ids_sorted()
        .into_iter()
        .filter_map(|id| play.get::<concordia_scene::builtin::Velocity>(id))
        .map(|v| v.linear.length())
        .collect();
    assert_eq!(
        moving.len(),
        13,
        "ten pyramid boxes and three dropped boxes are dynamic"
    );
    assert!(moving.iter().all(|s| *s < 0.05), "settled: {moving:?}");
}

#[test]
fn projects_without_an_input_map_have_no_input_module() {
    let project = Project::load(&examples().join("m0-sandbox")).unwrap();
    assert!(project.modules().unwrap().is_empty());
}

#[test]
fn assets_module_imports_fbx_through_the_api() {
    use concordia_api::{Engine, EngineConfig};
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n").unwrap();
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fbx/skinned.fbx");
    std::fs::copy(fixture, dir.path().join("skinned.fbx")).unwrap();
    let project = Project::load(dir.path()).unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.modules = project.modules().unwrap();
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    let result = engine
        .call(
            s,
            "asset.import",
            json!({"path": "skinned.fbx", "actor": "agent:test"}),
        )
        .unwrap();
    let subs = result["sub_assets"].to_string();
    for sub in ["mesh/Body/0", "skin/0", "material/Skin"] {
        assert!(subs.contains(sub), "{sub}: {result}");
    }
}

#[test]
fn assets_module_imports_obj_through_the_api() {
    use concordia_api::{Engine, EngineConfig};
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n").unwrap();
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../concordia-import-obj/tests/fixtures");
    for name in ["groups.obj", "groups.mtl", "checker.png"] {
        std::fs::copy(fixtures.join(name), dir.path().join(name)).unwrap();
    }
    let project = Project::load(dir.path()).unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.modules = project.modules().unwrap();
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    let result = engine
        .call(
            s,
            "asset.import",
            json!({"path": "groups.obj", "actor": "agent:test"}),
        )
        .unwrap();
    let subs = result["sub_assets"].to_string();
    for sub in [
        "mesh/Base/0",
        "mesh/Base/1",
        "mesh/Lid/0",
        "material/Red",
        "texture/checker",
    ] {
        assert!(subs.contains(sub), "{sub}: {result}");
    }
}

#[test]
fn assets_module_imports_gltf_through_the_api() {
    use concordia_api::{Engine, EngineConfig};
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n").unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../concordia-import-gltf/tests/fixtures/two_nodes.gltf");
    std::fs::copy(fixture, dir.path().join("two_nodes.gltf")).unwrap();
    let project = Project::load(dir.path()).unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.modules = project.modules().unwrap();
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    let result = engine
        .call(
            s,
            "asset.import",
            json!({"path": "two_nodes.gltf", "actor": "agent:test"}),
        )
        .unwrap();
    assert!(
        result["sub_assets"].to_string().contains("mesh/Tri/0"),
        "{result}"
    );
    let schema = engine
        .call(s, "schema.get", json!({"name": "MeshRenderer"}))
        .unwrap();
    assert_eq!(schema["schema"]["title"], "MeshRenderer");
}

#[test]
fn m1_stack_scene_capture_shows_the_settled_stack() {
    use base64::Engine as _;
    use concordia_api::{Engine, EngineConfig};
    use serde_json::json;

    if let Err(concordia_rhi::RhiError::NoDevice { reason }) = concordia_rhi_metal::new_headless() {
        assert!(
            !concordia_testkit::gpu_required(),
            "CONCORDIA_REQUIRE_GPU=1 but no device: {reason}"
        );
        return;
    }
    let root = examples().join("m1-physics-stack");
    let project = Project::load(&root).unwrap();
    let mut config = EngineConfig::new(&root);
    config.modules = project.modules().unwrap();
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let main = project.manifest.scene.main.clone().unwrap();
    engine
        .call(session, "scene.open", json!({ "path": main }))
        .unwrap();
    engine
        .call(session, "sim.step", json!({"ticks": 180}))
        .unwrap();
    let shot = engine
        .call(
            session,
            "capture.screenshot",
            json!({"world": "play", "width": 640, "height": 360}),
        )
        .unwrap();
    assert_eq!(shot["sim_tick"], 180);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(shot["image"]["data_base64"].as_str().unwrap())
        .unwrap();
    if let Some(path) = std::env::var_os("CONCORDIA_KEEP_CAPTURE") {
        std::fs::write(path, &bytes).unwrap();
    }
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut rgba).unwrap();
    let pixels = rgba.as_chunks::<4>().0;
    let covered = pixels.iter().filter(|p| **p != pixels[0]).count() * 100 / pixels.len();
    assert!(
        covered > 30,
        "ground and boxes cover the view, not just the clear color: {covered}%"
    );
    let mut colors: Vec<&[u8; 4]> = pixels.iter().collect();
    colors.sort_unstable();
    colors.dedup();
    assert!(
        colors.len() > 10,
        "lit faces have distinct shades: {} colors",
        colors.len()
    );
}

#[test]
fn studio_section_enables_the_studio_module() {
    let (_dir, project) = project_with("[studio]\n");
    let project = project.unwrap();
    assert_eq!(project.manifest.studio.as_ref().unwrap().dir, "studio");
    let names: Vec<&str> = project
        .modules()
        .unwrap()
        .iter()
        .map(|m| m.name())
        .collect();
    assert_eq!(names, ["studio"]);
}

#[test]
fn studio_dir_must_stay_inside_the_project() {
    let (_dir, project) = project_with("[studio]\ndir = \"../team\"\n");
    let err = project.unwrap_err();
    assert!(err.to_string().contains("inside the project"), "{err}");
}

#[test]
fn scripts_section_enables_the_scripts_module_last() {
    let (_dir, project) = project_with(
        "[studio]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/brain.wasm\"\n\n[[scripts.module]]\nkind = \"native\"\npath = \"target/debug/libmover\"\nsource = \"scripts/mover/src\"\n",
    );
    let project = project.unwrap();
    let scripts = project.manifest.scripts.as_ref().unwrap();
    assert_eq!(scripts.module.len(), 2);
    assert_eq!(
        scripts.module[1].source.as_deref(),
        Some("scripts/mover/src")
    );
    let names: Vec<&str> = project
        .modules()
        .unwrap()
        .iter()
        .map(|m| m.name())
        .collect();
    assert_eq!(
        names,
        ["studio", "scripts"],
        "after every module whose types scripts may use"
    );
    let (_dir, empty) = project_with("[scripts]\n");
    assert!(empty.unwrap().manifest.scripts.unwrap().module.is_empty());
}

#[test]
fn engine_config_applies_the_manifests_sim_and_journal_settings() {
    let (dir, project) =
        project_with("[sim]\nrate_hz = 30\nseed = 42\n\n[journal]\nsync = false\n\n[replay]\n");
    let config = project.unwrap().engine_config().unwrap();
    assert_eq!(config.project, dir.path());
    assert_eq!((config.sim_seed, config.sim_rate.hz()), (42, 30));
    assert!(!config.journal.sync);
    let names: Vec<&str> = config.modules.iter().map(|m| m.name()).collect();
    assert_eq!(names, ["replay"]);
    let (_dir, bad) = project_with("[sim]\nrate_hz = 0\n");
    let err = bad.unwrap().engine_config().unwrap_err();
    assert!(err.to_string().contains("rate_hz"), "{err}");
}

#[test]
fn replay_section_enables_the_replay_module_before_scripts() {
    let names = |toml: &str| -> Vec<String> {
        let (_dir, project) = project_with(toml);
        let modules = project.unwrap().modules().unwrap();
        modules.iter().map(|m| m.name().to_owned()).collect()
    };
    assert_eq!(names("[replay]\n"), ["replay"]);
    assert_eq!(names("[scripts]\n\n[replay]\n"), ["replay", "scripts"]);
    assert!(
        names("[scripts]\n").iter().all(|n| n != "replay"),
        "off without [replay]"
    );
    let (_dir, unknown) = project_with("[replay]\ndir = \"x\"\n");
    assert!(
        unknown.unwrap_err().to_string().contains("dir"),
        "no keys yet"
    );
}

#[test]
fn script_paths_must_stay_inside_the_project_and_name_a_kind() {
    let (_dir, project) =
        project_with("[[scripts.module]]\nkind = \"wasm\"\npath = \"../brain.wasm\"\n");
    let err = project.unwrap_err();
    assert!(err.to_string().contains("inside the project"), "{err}");
    let (_dir, project) = project_with("[[scripts.module]]\nkind = \"lua\"\npath = \"x.lua\"\n");
    let err = project.unwrap_err();
    assert!(err.to_string().contains("lua"), "{err}");
    let (_dir, project) =
        project_with("[[scripts.module]]\nkind = \"native\"\npath = \"lib\"\nsource = \"/abs\"\n");
    assert!(
        project
            .unwrap_err()
            .to_string()
            .contains("inside the project")
    );
}

/// The m2-scripting example needs its module built first (`just wasm` writes `build/`).
#[test]
fn m2_scripting_example_spawns_and_runs_its_wanderers() {
    use concordia_api::{Engine, EngineConfig};
    use serde_json::{Value, json};

    let root = examples().join("m2-scripting");
    assert!(
        root.join("build/wanderers.wasm").is_file(),
        "examples/m2-scripting/build/wanderers.wasm is missing (run `just wasm`)"
    );
    let project = Project::load(&root).unwrap();
    let mut config = EngineConfig::new(&root);
    config.modules = project.modules().unwrap();
    config.threads = std::num::NonZeroUsize::MIN;
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let mut call = |method: &str, params: Value| {
        engine
            .call(session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    };
    let templates = call("entity.templates", json!({}));
    let wanderer = templates["templates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "wanderer")
        .unwrap_or_else(|| panic!("{templates}"))
        .clone();
    assert_eq!(
        wanderer["traits"],
        json!(["wanderers.Wanderer"]),
        "{wanderer}"
    );
    call("scene.open", json!({"path": "scenes/main.scene.ron"}));
    call("sim.step", json!({"ticks": 120}));
    let page = |cursor: Option<String>| json!({"with": ["wanderers.Position"], "world": "play", "limit": 1000, "cursor": cursor});
    let rows = call("query.run", page(None))["rows"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(rows.len(), 200, "the spawner placed every wanderer");
    let moved = rows
        .iter()
        .filter(|r| r["components"]["wanderers.Position"] != json!({"x": 0.0, "y": 0.0}))
        .count();
    assert_eq!(moved, 200, "every wanderer walked");
}

/// `[render] temporal` (`own` by default since M9 9.0b6) picks the temporal resolve and `upscale` (1.0, 1.5 or 2.0)
/// its ratio (M4 4.6); anything else is refused when the project loads, naming the key.
#[test]
fn temporal_settings_read_from_the_manifest() {
    use concordia_render::temporal::{TemporalBackend, Upscale};
    let render = |text: &str| {
        let (_dir, project) = project_with(text);
        project.map(|p| p.manifest.render.unwrap_or_default())
    };
    let default = render("[render]\n").unwrap();
    assert_eq!(
        (default.temporal, default.upscale),
        (TemporalBackend::own, Upscale::X1)
    );
    let off = render("[render]\ntemporal = \"off\"\n").unwrap();
    assert_eq!(off.temporal, TemporalBackend::off);
    let on = render("[render]\ntemporal = \"own\"\nupscale = 1.5\n").unwrap();
    assert_eq!(
        (on.temporal, on.upscale),
        (TemporalBackend::own, Upscale::X1_5)
    );
    let apple = render("[render]\ntemporal = \"metalfx\"\nupscale = 2.0\n").unwrap();
    assert_eq!(
        (apple.temporal, apple.upscale),
        (TemporalBackend::metalfx, Upscale::X2)
    );
    for (bad, words) in [
        ("upscale = 1.25", ["upscale", "1.0, 1.5 or 2.0"]),
        ("temporal = \"fsr\"", ["temporal", "fsr"]),
    ] {
        let err = render(&format!("[render]\n{bad}\n")).unwrap_err();
        assert!(matches!(err, AppError::Manifest { .. }), "{err}");
        let text = err.to_string();
        for w in words {
            assert!(text.contains(w), "{bad}: {text}");
        }
    }
}

/// `[render] shadows` (`vsm` by default since M9 9.0b6) picks the shadow technique and `[render.vsm]`
/// sizes the virtual shadow maps; bad values and unknown keys are refused when the project loads,
/// naming the key.
#[test]
fn shadows_setting_parses_and_rejects_unknown_keys() {
    use concordia_render::vsm::ShadowTechnique;
    let render = |text: &str| {
        let (_dir, project) = project_with(text);
        project.map(|p| p.manifest.render.unwrap_or_default())
    };
    let default = render("[render]\n").unwrap();
    assert_eq!(default.shadows, ShadowTechnique::vsm);
    let csm = render("[render]\nshadows = \"csm\"\n").unwrap();
    assert_eq!(csm.shadows, ShadowTechnique::csm);
    assert_eq!(default.vsm.pool_pages, 4096);
    let on = render("[render]\nshadows = \"vsm\"\n[render.vsm]\npool_pages = 512\nlevels = 10\n")
        .unwrap();
    assert_eq!(on.shadows, ShadowTechnique::vsm);
    assert_eq!((on.vsm.pool_pages, on.vsm.levels), (512, 10));
    for (bad, words) in [
        ("[render]\nshadows = \"rt\"\n", ["shadows", "rt"]),
        ("[render.vsm]\npool_pages = 1\n", ["pool_pages", "64"]),
        ("[render.vsm]\nclipmaps = 3\n", ["clipmaps", "unknown"]),
    ] {
        let err = render(bad).unwrap_err();
        assert!(matches!(err, AppError::Manifest { .. }), "{err}");
        let text = err.to_string();
        for w in words {
            assert!(text.contains(w), "{bad}: {text}");
        }
    }
}

/// `[render] gi` (`photon` by default since M9 9.10) picks the GI technique and `[render.probes]` sizes its volume (M4
/// 4.8); bad values and unknown keys are refused when the project loads, naming the key.
#[test]
fn gi_setting_parses_and_rejects_bad_values() {
    use concordia_render::gi::GiTechnique;
    let render = |text: &str| {
        let (_dir, project) = project_with(text);
        project.map(|p| p.manifest.render.unwrap_or_default())
    };
    let default = render("[render]\n").unwrap();
    assert_eq!(default.gi, GiTechnique::photon);
    assert_eq!(default.probes.rays, 256);
    let off = render("[render]\ngi = \"off\"\n").unwrap();
    assert_eq!(off.gi, GiTechnique::off);
    let on = render("[render]\ngi = \"probes\"\n[render.probes]\nrays = 64\nprobes = [16, 4, 16]\nspacing = 2.0\n")
        .unwrap();
    assert_eq!(on.gi, GiTechnique::probes);
    assert_eq!(
        (on.probes.rays, on.probes.probes, on.probes.spacing),
        (64, [16, 4, 16], 2.0)
    );
    for (bad, words) in [
        ("[render]\ngi = \"lumen\"\n", ["gi", "lumen"]),
        ("[render.probes]\nrays = 0\n", ["rays", "1..=512"]),
        ("[render.probes]\ncascades = 2\n", ["cascades", "unknown"]),
    ] {
        let err = render(bad).unwrap_err();
        assert!(matches!(err, AppError::Manifest { .. }), "{err}");
        let text = err.to_string();
        for w in words {
            assert!(text.contains(w), "{bad}: {text}");
        }
    }
}

/// `[render] gi_tier` (M9 9.9b) picks Photon's tier (`low`, `medium`, `high`, `epic`; none: the
/// device's default); a bad name is refused when the project loads, naming the key and the value.
#[test]
fn gi_tier_parses_and_rejects_bad_names() {
    use concordia_render::gi::{GiTechnique, GiTier};
    let render = |text: &str| {
        let (_dir, project) = project_with(text);
        project.map(|p| p.manifest.render.unwrap_or_default())
    };
    assert_eq!(render("[render]\n").unwrap().gi_tier, None);
    let set = render("[render]\ngi = \"photon\"\ngi_tier = \"medium\"\n").unwrap();
    assert_eq!(
        (set.gi, set.gi_tier),
        (GiTechnique::photon, Some(GiTier::medium))
    );
    let err = render("[render]\ngi = \"photon\"\ngi_tier = \"ultra\"\n").unwrap_err();
    assert!(matches!(err, AppError::Manifest { .. }), "{err}");
    let text = err.to_string();
    for word in ["gi_tier", "ultra", "medium"] {
        assert!(text.contains(word), "{text}");
    }
}

/// `[render.fog]` (on, 160 × 90 × 64 froxels to 100 m by default) sets how a scene's `Fog` is
/// drawn (M9 9.8a2); bad values and unknown keys are refused when the project loads, naming the key.
#[test]
fn fog_setting_parses_and_rejects_bad_values() {
    let render = |text: &str| {
        let (_dir, project) = project_with(text);
        project.map(|p| p.manifest.render.unwrap_or_default())
    };
    let default = render("[render]\n").unwrap();
    assert!(default.fog.enabled);
    assert_eq!(default.fog.grid, [160, 90, 64]);
    let set = render("[render.fog]\nenabled = false\ngrid = [80, 45, 32]\nmax_distance = 40.0\n")
        .unwrap();
    assert_eq!(
        (set.fog.enabled, set.fog.grid, set.fog.max_distance),
        (false, [80, 45, 32], 40.0)
    );
    for (bad, words) in [
        ("[render.fog]\ngrid = [0, 90, 64]\n", ["grid", "1..=256"]),
        (
            "[render.fog]\nmax_distance = -1.0\n",
            ["max_distance", "0.1"],
        ),
        ("[render.fog]\ndensity = 0.1\n", ["density", "unknown"]),
    ] {
        let err = render(bad).unwrap_err();
        assert!(matches!(err, AppError::Manifest { .. }), "{err}");
        let text = err.to_string();
        for w in words {
            assert!(text.contains(w), "{bad}: {text}");
        }
    }
}

/// `[render] closure_budget` may lower the platform's closure budget (8 on Metal) but never raise
/// it: values outside 1..=8 are refused when the project loads (ADR-0068).
#[test]
fn project_cannot_raise_the_closure_budget() {
    for bad in ["9", "0", "255"] {
        let (_dir, project) = project_with(&format!("[render]\nclosure_budget = {bad}\n"));
        let err = project.unwrap_err();
        assert!(matches!(err, AppError::Manifest { .. }), "{err}");
        let text = err.to_string();
        assert!(text.contains("[render] closure_budget"), "{text}");
        assert!(text.contains("1..=8"), "{text}");
        assert!(text.contains("only lower"), "{text}");
    }
    let (_dir, project) = project_with("[render]\nclosure_budget = 3\n");
    let project = project.unwrap();
    assert_eq!(
        project.closure_budget().map(|b| b.get()),
        Some(3),
        "a lower budget is kept"
    );
    let (_dir, project) = project_with("[render]\n");
    assert_eq!(
        project.unwrap().closure_budget(),
        None,
        "none: the platform's"
    );
}

#[test]
fn the_projects_closure_budget_reaches_the_renderer() {
    use concordia_api::Engine;
    use serde_json::json;

    if let Err(concordia_rhi::RhiError::NoDevice { reason }) = concordia_rhi_metal::new_headless() {
        assert!(
            !concordia_testkit::gpu_required(),
            "CONCORDIA_REQUIRE_GPU=1 but no device: {reason}"
        );
        return;
    }
    let (dir, project) = project_with("[render]\nclosure_budget = 2\n");
    let mut engine = Engine::new(project.unwrap().engine_config().unwrap()).unwrap();
    let s = engine.open_session();
    let scene = json!({"path": "scenes/a.scene.ron", "name": "A", "actor": "agent:test"});
    engine.call(s, "scene.new", scene).unwrap();
    engine
        .call(s, "entity.spawn", json!({"actor": "agent:test", "components": {
            "Transform": {"translation": [0.0, 0.0, 3.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Camera": {},
        }}))
        .unwrap();
    engine
        .call(s, "capture.screenshot", json!({"width": 16, "height": 16}))
        .unwrap();
    let frame = engine.call(s, "render.stats", json!({})).unwrap()["frame"].clone();
    assert_eq!(frame["closure_budget"], 2, "{frame}");
    drop(dir);
}

/// `[render] perf_mode = true` times every frame's passes (`render.stats` `passes`); off by default.
#[test]
fn the_projects_perf_mode_reaches_the_renderer() {
    use concordia_api::Engine;
    use serde_json::json;

    if let Err(concordia_rhi::RhiError::NoDevice { reason }) = concordia_rhi_metal::new_headless() {
        assert!(
            !concordia_testkit::gpu_required(),
            "CONCORDIA_REQUIRE_GPU=1 but no device: {reason}"
        );
        return;
    }
    for (manifest, want) in [
        ("[render]\nperf_mode = true\n", "measured"),
        ("[render]\n", "off"),
    ] {
        let (dir, project) = project_with(manifest);
        let mut engine = Engine::new(project.unwrap().engine_config().unwrap()).unwrap();
        let s = engine.open_session();
        let scene = json!({"path": "scenes/a.scene.ron", "name": "A", "actor": "agent:test"});
        engine.call(s, "scene.new", scene).unwrap();
        engine
            .call(s, "entity.spawn", json!({"actor": "agent:test", "components": {
                "Transform": {"translation": [0.0, 0.0, 3.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "Camera": {},
            }}))
            .unwrap();
        engine
            .call(s, "capture.screenshot", json!({"width": 16, "height": 16}))
            .unwrap();
        let frame = engine.call(s, "render.stats", json!({})).unwrap()["frame"].clone();
        assert_eq!(frame["pass_timing"], want, "{manifest}: {frame}");
        drop(dir);
    }
}

/// The project's default reference exposure for imported emission is its main scene camera's
/// EV100 (ADR-0102): the highest-priority camera, ties to the lowest id; none without a camera.
#[test]
fn the_default_emission_reference_is_the_main_cameras_ev() {
    let lamplight = Project::load(&examples().join("m2-lamplight")).unwrap();
    assert_eq!(lamplight.main_camera_ev100(), Some(0.0));
    let stack = Project::load(&examples().join("m1-physics-stack")).unwrap();
    assert_eq!(stack.main_camera_ev100(), Some(15.0));
    let (_dir, bare) = project_with("[project]\nname = \"bare\"\n");
    assert_eq!(
        bare.unwrap().main_camera_ev100(),
        None,
        "no main scene, no camera"
    );
    let (dir, two) =
        project_with("[project]\nname = \"two\"\n[scene]\nmain = \"main.scene.ron\"\n");
    let camera = |id: &str, ev: f32, priority: i32| {
        format!(
            r#"Entity(id: "0193a1c2-7e40-7000-8000-0000000000{id}", components: {{"Camera": (exposure_ev100: {ev}, priority: {priority})}}),"#
        )
    };
    let scene = format!(
        r#"Scene(format: 1, id: "0193a1c2-7e40-7000-8000-000000000001", name: "Two", entities: [{} {} {}])"#,
        camera("a1", 3.0, 0),
        camera("a3", 12.0, 5),
        camera("a2", 9.0, 5),
    );
    std::fs::write(dir.path().join("main.scene.ron"), scene).unwrap();
    assert_eq!(
        two.unwrap().main_camera_ev100(),
        Some(9.0),
        "priority 5 wins; of the two, the lower id"
    );
}

/// `[render] backend` (auto, metal or vulkan) picks the GPU backend; `CONCORDIA_BACKEND` beats it
/// (ADR-0088, M4 4.1v(b)).
#[test]
fn render_backend_comes_from_the_env_then_the_project_then_auto() {
    use concordia_rhi::Backend;
    use concordia_rhi_select::BackendChoice;
    let (_dir, project) = project_with("[render]\nbackend = \"vulkan\"\n");
    let project = project.unwrap();
    assert_eq!(project.backend_choice(), BackendChoice::Vulkan);
    assert_eq!(project.render_backend_with(None).unwrap(), Backend::Vulkan);
    assert_eq!(
        project.render_backend_with(Some("metal")).unwrap(),
        Backend::Metal
    );
    let err = project.render_backend_with(Some("dx12")).unwrap_err();
    assert!(matches!(err, AppError::Backend(_)), "{err}");
    assert!(err.to_string().contains("CONCORDIA_BACKEND"), "{err}");
    for manifest in ["[render]\n", ""] {
        let (_dir, project) = project_with(manifest);
        assert_eq!(
            project.unwrap().backend_choice(),
            BackendChoice::Auto,
            "{manifest:?}"
        );
    }
    let (_dir, project) = project_with("[render]\nbackend = \"dx12\"\n");
    let err = project.unwrap_err();
    assert!(matches!(err, AppError::Manifest { .. }), "{err}");
    let text = err.to_string();
    assert!(text.contains("dx12") && text.contains("vulkan"), "{text}");
}

/// Whether this machine's device has mesh shaders; `None` (skip) without a device.
fn mesh_shaders() -> Option<bool> {
    match concordia_rhi_metal::new_headless() {
        Ok(device) => Some(device.caps().mesh_shaders),
        Err(concordia_rhi::RhiError::NoDevice { reason }) => {
            assert!(
                !concordia_testkit::gpu_required(),
                "CONCORDIA_REQUIRE_GPU=1 but no device: {reason}"
            );
            None
        }
        Err(other) => panic!("{other}"),
    }
}

/// `render.stats`' frame after capturing an imported dense ball, seen from +Z, in a project with
/// `manifest`.
fn ball_frame(manifest: &str) -> serde_json::Value {
    use concordia_api::Engine;
    use serde_json::json;
    // 9,216 triangles: over `auto`'s 8,192, so the import builds meshlets.
    let glb =
        concordia_gen::glb::write_glb(&concordia_assets::shapes::sphere(1.0, 96, 48)).unwrap();
    let (dir, project) = project_with(manifest);
    std::fs::write(dir.path().join("ball.glb"), &glb).unwrap();
    let mut engine = Engine::new(project.unwrap().engine_config().unwrap()).unwrap();
    let s = engine.open_session();
    let scene = json!({"path": "scenes/a.scene.ron", "name": "A", "actor": "agent:test"});
    engine.call(s, "scene.new", scene).unwrap();
    let id = engine
        .call(
            s,
            "asset.import",
            json!({"path": "ball.glb", "actor": "agent:test"}),
        )
        .unwrap()["id"]
        .clone();
    let mesh = format!("asset:{}#mesh/mesh/0", id.as_str().unwrap());
    for components in [
        json!({
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "MeshRenderer": {"mesh": mesh, "material": "builtin:material/default"},
        }),
        json!({
            "Transform": {"translation": [0.0, 0.0, 3.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Camera": {},
        }),
    ] {
        engine
            .call(
                s,
                "entity.spawn",
                json!({"actor": "agent:test", "components": components}),
            )
            .unwrap();
    }
    engine
        .call(s, "capture.screenshot", json!({"width": 32, "height": 32}))
        .unwrap();
    let frame = engine.call(s, "render.stats", json!({})).unwrap()["frame"].clone();
    drop(dir);
    frame
}

/// `[render] meshlets` (on by default) draws imported dense meshes through the meshlet path, and
/// `render.stats` says so; `false` keeps everything on the M1 path.
#[test]
fn the_projects_meshlets_setting_reaches_the_renderer() {
    let Some(mesh_shaders) = mesh_shaders() else {
        return;
    };
    // Metal 3 devices draw meshlets with mesh shaders (4.3b), older ones through compute.
    let on = if mesh_shaders {
        "mesh_shader"
    } else {
        "compute_indirect"
    };
    for (manifest, path, instances) in [
        ("[assets]\n[render]\n", on, 1),
        ("[assets]\n[render]\nmeshlets = false\n", "forward", 0),
    ] {
        let frame = ball_frame(manifest);
        assert_eq!(frame["raster_path"], path, "{manifest}: {frame}");
        assert_eq!(
            frame["meshlets"]["instances"], instances,
            "{manifest}: {frame}"
        );
    }
}

/// `[render] temporal` and `upscale` reach the renderer: `render.stats` reports the own resolve at
/// the internal size (M4 4.6); the own resolve by default (M9 9.0b6), `off` turns it off.
#[test]
fn the_projects_temporal_setting_reaches_the_renderer() {
    if mesh_shaders().is_none() {
        return;
    }
    let on =
        ball_frame("[assets]\n[render]\ntemporal = \"own\"\nupscale = 2.0\n")["temporal"].clone();
    assert_eq!(on["backend"], "own", "{on}");
    assert_eq!(on["internal"], serde_json::json!([16, 16]), "{on}");
    let default = ball_frame("[assets]\n[render]\n")["temporal"].clone();
    assert_eq!(default["backend"], "own", "{default}");
    let off = ball_frame("[assets]\n[render]\ntemporal = \"off\"\n")["temporal"].clone();
    assert_eq!(off["backend"], "off", "{off}");
}

/// `[render] shadows` (`vsm` by default since M9 9.0b6) reaches the renderer: `render.stats` `shadows` reports
/// what the project asked for (M4 4.7).
#[test]
fn the_projects_shadow_setting_reaches_the_renderer() {
    if mesh_shaders().is_none() {
        return;
    }
    let vsm = ball_frame("[assets]\n[render]\n")["shadows"].clone();
    assert_eq!(vsm["requested"], "vsm", "{vsm}");
    let csm = ball_frame("[assets]\n[render]\nshadows = \"csm\"\n")["shadows"].clone();
    assert_eq!(csm["requested"], "csm", "{csm}");
}

/// `[render] culling` (on by default) culls the ball's far side on the GPU (M4 4.4); `false`
/// draws every candidate meshlet.
#[test]
fn the_projects_culling_setting_reaches_the_renderer() {
    if mesh_shaders().is_none() {
        return;
    }
    let on = ball_frame("[assets]\n[render]\n")["meshlets"].clone();
    assert!(
        on["after_cone"].as_u64() < on["candidates"].as_u64(),
        "the far side fails the cone test: {on}"
    );
    let off = ball_frame("[assets]\n[render]\nculling = false\n")["meshlets"].clone();
    assert_eq!(off["after_cone"], off["candidates"], "{off}");
    assert_eq!(off["meshlets"], off["candidates"], "{off}");
}

#[test]
fn an_ai_section_adds_the_ai_module_with_its_budget() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("concordia.toml"),
        "[ai]\nagents_per_tick = 16\n",
    )
    .unwrap();
    let project = Project::load(dir.path()).unwrap();
    let names: Vec<&str> = project
        .modules()
        .unwrap()
        .iter()
        .map(|m| m.name())
        .collect();
    assert!(names.contains(&"ai"), "{names:?}");
    std::fs::write(
        dir.path().join("concordia.toml"),
        "[ai]\nsight_per_tick = 8\npreload = [\"ai/pup.bt.ron\"]\n",
    )
    .unwrap();
    let ai = Project::load(dir.path()).unwrap().manifest.ai.unwrap();
    assert_eq!(ai.sight_per_tick.get(), 8);
    assert_eq!(ai.preload, ["ai/pup.bt.ron"]);
    std::fs::write(
        dir.path().join("concordia.toml"),
        "[ai]\nagents_per_tick = 0\n",
    )
    .unwrap();
    assert!(
        Project::load(dir.path()).is_err(),
        "a zero budget is refused"
    );
}

/// M23a: a game that doesn't want the engine's intelligence pays nothing for it.
#[test]
fn a_project_without_ai_adds_no_ai_work() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[physics]\n").unwrap();
    let modules = Project::load(dir.path()).unwrap().modules().unwrap();
    assert!(modules.iter().all(|m| m.name() != "ai"));
}

/// M9 9.0b6 (P8): a project renders with temporal anti-aliasing and virtual shadow maps unless it
/// says otherwise, with a `[render]` section or without one.
#[test]
fn default_render_settings_are_taa_and_vsm() {
    use concordia_render::temporal::TemporalBackend;
    use concordia_render::vsm::ShadowTechnique;
    let section = concordia_app::RenderSection::default();
    assert_eq!(section.temporal, TemporalBackend::own);
    assert_eq!(section.shadows, ShadowTechnique::vsm);
    let (_dir, project) = project_with("[render]\n");
    let render = project.unwrap().manifest.render.unwrap_or_default();
    assert_eq!(
        (render.temporal, render.shadows),
        (TemporalBackend::own, ShadowTechnique::vsm)
    );
}

/// A new project (no `[render]` keys) renders with TAA, VSM and Photon (M9 9.10, P8): Photon where
/// the caps allow it (`high` with hardware ray tracing, else `medium`), the probes where they can't;
/// this machine's device runs what its caps choose, and `render.stats` says so.
#[test]
fn a_new_project_runs_photon_where_the_caps_allow_and_probes_elsewhere() {
    use concordia_render::gi::{Gi, GiTechnique, GiTier, photon_supported};
    use concordia_render::temporal::TemporalBackend;
    use concordia_render::vsm::ShadowTechnique;
    use concordia_rhi::{CapsMask, RhiCaps};
    let (_dir, project) = project_with("[assets]\n[render]\n");
    let project = project.unwrap();
    let r = project.manifest.render.clone().unwrap();
    assert_eq!(
        (r.temporal, r.shadows, r.gi, r.gi_tier),
        (
            TemporalBackend::own,
            ShadowTechnique::vsm,
            GiTechnique::photon,
            None
        )
    );
    let gi = Gi {
        technique: r.gi,
        settings: r.probes,
        tier: r.gi_tier,
    };
    let device = match concordia_rhi_select::new_headless(project.render_backend().unwrap()) {
        Ok(device) => device,
        Err(concordia_rhi::RhiError::NoDevice { reason }) => {
            assert!(
                !concordia_testkit::gpu_required(),
                "CONCORDIA_REQUIRE_GPU=1 but no device: {reason}"
            );
            return;
        }
        Err(other) => panic!("{other}"),
    };
    let caps = device.caps().clone();
    drop(device);
    let capable = RhiCaps {
        bindless: true,
        max_texture_3d: caps.max_texture_3d.max(256),
        ray_tracing: true,
        hw_ray_tracing: true,
        ..caps.clone()
    };
    assert_eq!(
        gi.runs_on(&capable),
        (GiTechnique::photon, Some(GiTier::high))
    );
    let software = capable.masked(&CapsMask {
        ray_tracing: true,
        ..CapsMask::default()
    });
    assert_eq!(
        gi.runs_on(&software),
        (GiTechnique::photon, Some(GiTier::medium)),
        "ray tracing masked: Photon traces the distance field"
    );
    for (what, no_photon) in [
        (
            "no 3D textures",
            RhiCaps {
                max_texture_3d: 0,
                ..capable.clone()
            },
        ),
        (
            "no bindless resources",
            RhiCaps {
                bindless: false,
                ..software.clone()
            },
        ),
    ] {
        assert_eq!(
            gi.runs_on(&no_photon),
            (GiTechnique::probes, Some(GiTier::low)),
            "{what}: the probes"
        );
    }
    let (here, name) = if photon_supported(&caps).is_ok() {
        (GiTechnique::photon, "photon")
    } else {
        (GiTechnique::probes, "probes")
    };
    assert_eq!(gi.runs_on(&caps).0, here, "{}", caps.device_name);
    let ran = ball_frame("[assets]\n[render]\n")["gi"].clone();
    assert_eq!(ran["technique"], name, "{ran}");
}

#[test]
fn vfx_section_adds_the_module_its_types_and_its_importers() {
    use concordia_api::{Engine, EngineConfig};
    use serde_json::json;

    let (_dir, project) = project_with("[vfx]\nmax_catch_up_ticks = 2\n");
    let project = project.unwrap();
    assert_eq!(project.manifest.vfx.unwrap().max_catch_up_ticks.get(), 2);
    let names: Vec<&str> = project
        .modules()
        .unwrap()
        .iter()
        .map(|m| m.name())
        .collect();
    assert_eq!(names, ["vfx"]);
    let (_dir, unknown) = project_with("[vfx]\nordering = \"atomic\"\n");
    assert!(unknown.unwrap_err().to_string().contains("ordering"));

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), "[assets]\n\n[vfx]\n").unwrap();
    let effect = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../concordia-sparx/tests/fixtures/puff.vfx.ron"
    );
    std::fs::copy(effect, dir.path().join("puff.vfx.ron")).unwrap();
    let project = Project::load(dir.path()).unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.modules = project.modules().unwrap();
    let core = concordia_api::methods().names().count();
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    let result = engine
        .call(
            s,
            "asset.import",
            json!({"path": "puff.vfx.ron", "actor": "agent:test"}),
        )
        .unwrap();
    assert!(result["id"].is_string(), "{result}");
    let listed = engine.call(s, "asset.list", json!({})).unwrap();
    assert!(
        listed.to_string().contains("\"importer\":\"vfx\""),
        "imported by the vfx importer: {listed}"
    );
    for name in [
        "VfxEffect",
        "VfxBurst",
        "VfxRuntime",
        "Effect",
        "Emitter",
        "ModuleDescriptor",
    ] {
        let schema = engine
            .call(s, "schema.get", json!({"name": name}))
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(schema["schema"]["title"], name);
    }
    let root = engine
        .call(s, "schema.get", json!({"name": "Effect"}))
        .unwrap();
    assert!(
        root["schema"]["properties"]["emitters"].is_object(),
        "`Effect` is the .vfx.ron document, no longer clashing with the component: {root}"
    );
    let assets_only = {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("concordia.toml"), "[assets]\n").unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.modules = Project::load(dir.path()).unwrap().modules().unwrap();
        Engine::new(config).unwrap().methods().names().count()
    };
    assert_eq!(
        engine.methods().names().count(),
        assets_only + 2,
        "[vfx] adds vfx.validate and vfx.stats"
    );
    assert!(engine.methods().names().count() >= core);
}

#[test]
fn vfx_methods_exist_only_with_the_vfx_module() {
    use concordia_api::{Engine, EngineConfig};
    use serde_json::json;

    let engine_for = |manifest: &str| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("concordia.toml"), manifest).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.modules = Project::load(dir.path()).unwrap().modules().unwrap();
        (dir, Engine::new(config).unwrap())
    };
    let vfx_methods = |engine: &Engine| -> Vec<String> {
        engine
            .methods()
            .names()
            .filter(|n| n.starts_with("vfx."))
            .map(str::to_owned)
            .collect()
    };
    let (_without, without) = engine_for("[assets]\n");
    assert!(
        vfx_methods(&without).is_empty(),
        "projects without [vfx] keep their tool set"
    );
    let (dir, mut with) = engine_for("[assets]\n\n[vfx]\n");
    assert_eq!(vfx_methods(&with), ["vfx.stats", "vfx.validate"]);

    // The app injects the kernel compiler (the Slang toolchain is there wherever tests compile
    // shaders), and without a renderer running Photon the SDF clipmap is unavailable.
    let effect = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../concordia-sparx/tests/fixtures/puff.vfx.ron"
    );
    std::fs::copy(effect, dir.path().join("puff.vfx.ron")).unwrap();
    let s = with.open_session();
    let result = with
        .call(s, "vfx.validate", json!({"path": "puff.vfx.ron"}))
        .unwrap();
    assert_eq!(result["ok"], true, "{result:#}");
    assert_eq!(result["compiled"], true, "{result:#}");
    let sdf = std::fs::read_to_string(effect).unwrap().replace(
        "builtin:vfx-module/drag\", args: { \"coefficient\": Lit(F32(1.5)) }",
        "builtin:vfx-module/collide_sdf\", args: {}",
    );
    std::fs::write(dir.path().join("sdf.vfx.ron"), sdf).unwrap();
    let result = with
        .call(s, "vfx.validate", json!({"path": "sdf.vfx.ron"}))
        .unwrap();
    assert!(result.to_string().contains("clipmap"), "{result:#}");
}

/// `[destruction.debris_burst]` (M11 11.8b) plays a Sparx effect, so it needs `[vfx]`; its
/// lifetime must be positive and its counts at least 1.
#[test]
fn debris_burst_needs_the_vfx_module() {
    let burst = "[destruction.debris_burst]\neffect = \"asset:0193a1c2-7e40-7000-8000-0000000000f1\"\nemitter = \"chips\"\n";
    let (_dir, project) = project_with(&format!("[destruction]\n{burst}"));
    let text = project.unwrap_err().to_string();
    assert!(text.contains("[destruction] debris_burst"), "{text}");
    assert!(text.contains("[vfx]"), "{text}");
    for bad in [
        "lifetime = 0.0",
        "particles_per_piece = 0",
        "max_particles = 0",
    ] {
        let (_dir, project) = project_with(&format!("[vfx]\n[destruction]\n{burst}{bad}\n"));
        assert!(project.is_err(), "{bad}");
    }
    let (_dir, project) = project_with(&format!("[vfx]\n[destruction]\n{burst}"));
    let project = project.unwrap();
    assert!(project.modules().is_ok());
    let inherits = |p: &Project| {
        let d = p.manifest.destruction.as_ref().unwrap();
        d.debris_burst.as_ref().unwrap().inherit_motion
    };
    assert!(!inherits(&project), "inheriting motion is opt-in");
    // The follow-up to 11.8b: the burst passes its inherited motion as effect parameters.
    let (_dir, project) = project_with(&format!(
        "[vfx]\n[destruction]\n{burst}inherit_motion = true\n"
    ));
    let project = project.unwrap();
    assert!(inherits(&project));
    assert!(project.modules().is_ok());
}

/// `[destruction.break_burst]` (11.8b follow-up: chips at every break, on top of the pieces) plays
/// a Sparx effect too: it needs `[vfx]`, a positive lifetime and positive particles per m².
#[test]
fn break_burst_needs_the_vfx_module() {
    let burst = "[destruction.break_burst]\neffect = \"asset:0193a1c2-7e40-7000-8000-0000000000f1\"\nemitter = \"chips\"\n";
    let (_dir, project) = project_with(&format!("[destruction]\n{burst}"));
    let text = project.unwrap_err().to_string();
    assert!(text.contains("[destruction] break_burst"), "{text}");
    assert!(text.contains("[vfx]"), "{text}");
    for bad in [
        "lifetime = 0.0",
        "particles_per_square_metre = 0.0",
        "particles_per_square_metre = -5.0",
        "max_particles = 0",
    ] {
        let (_dir, project) = project_with(&format!("[vfx]\n[destruction]\n{burst}{bad}\n"));
        assert!(project.is_err(), "{bad}");
    }
    let (_dir, project) = project_with(&format!(
        "[vfx]\n[destruction]\n{burst}inherit_motion = true\n"
    ));
    let project = project.unwrap();
    let d = project.manifest.destruction.as_ref().unwrap();
    let b = d.break_burst.as_ref().unwrap();
    assert_eq!(b.particles_per_square_metre, 100.0, "the default");
    assert!(b.inherit_motion);
    assert!(project.modules().is_ok());
}

/// `[physics] layer_pairs` (M5 5.8): when set, only those engine layer pairs collide (an import
/// carries Godot's per-object masks this way); unset, every layer collides. A layer past the
/// engine's 16 is refused when the project loads, naming the key.
#[test]
fn physics_layer_pairs_set_which_layers_collide() {
    use concordia_physics::PhysicsLayer;
    let settings = |text: &str| {
        let (_dir, project) = project_with(text);
        project.map(|p| p.manifest.physics.unwrap_or_default().settings())
    };
    let l = |n| PhysicsLayer::new(n).unwrap();
    let all = settings("[physics]\n").unwrap();
    assert!(all.collides(l(0), l(0)) && all.collides(l(3), l(9)));
    let pairs = settings("[physics]\nlayer_pairs = [[0, 1], [2, 1]]\n").unwrap();
    assert!(pairs.collides(l(0), l(1)) && pairs.collides(l(1), l(0)));
    assert!(pairs.collides(l(1), l(2)));
    assert!(
        !pairs.collides(l(0), l(0)),
        "a pair not listed doesn't collide"
    );
    assert!(!pairs.collides(l(0), l(2)));
    let err = settings("[physics]\nlayer_pairs = [[0, 16]]\n").unwrap_err();
    assert!(matches!(err, AppError::Manifest { .. }), "{err}");
    let text = err.to_string();
    assert!(
        text.contains("layer_pairs") && text.contains("16"),
        "{text}"
    );
}

/// The physics module gets the manifest's gravity and body cap, not the defaults.
#[test]
fn physics_settings_carry_gravity_and_max_bodies() {
    let (_dir, project) = project_with("[physics]\ngravity = [0.0, -3.5, 1.0]\nmax_bodies = 128\n");
    let settings = project.unwrap().manifest.physics.unwrap().settings();
    assert_eq!(settings.gravity.to_array(), [0.0, -3.5, 1.0]);
    assert_eq!(settings.max_bodies, 128);
}

/// `layer_pairs = []` would stop every collision, never what an import means: it is refused,
/// naming the key and the way to collide everything (leave it unset).
#[test]
fn physics_layer_pairs_refuse_an_empty_list() {
    let (_dir, project) = project_with("[physics]\nlayer_pairs = []\n");
    let err = project.unwrap_err();
    assert!(matches!(err, AppError::Manifest { .. }), "{err}");
    let text = err.to_string();
    assert!(
        text.contains("layer_pairs") && text.contains("empty") && text.contains("unset"),
        "{text}"
    );
}

#[test]
fn project_without_plugins_section_is_unchanged() {
    let manifests: Vec<_> = std::fs::read_dir(examples())
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("concordia.toml").exists())
        .collect();
    assert!(!manifests.is_empty());
    for root in manifests {
        let project = Project::load(&root).unwrap();
        assert!(project.manifest.plugins.is_none(), "{}", root.display());
        let text = toml::to_string(&project.manifest).unwrap();
        assert!(!text.contains("plugins"), "{}: {text}", root.display());
        let again: concordia_app::Manifest = toml::from_str(&text).unwrap();
        assert_eq!(again, project.manifest, "{}", root.display());
    }
    let default = toml::to_string(&concordia_app::Manifest::default()).unwrap();
    assert!(!default.contains("plugins"), "{default}");
}

#[test]
fn project_without_plugins_has_no_plugins_module() {
    let names = |manifest: &str| -> Vec<String> {
        let (_dir, project) = project_with(manifest);
        let modules = project.unwrap().modules().unwrap();
        modules.iter().map(|m| m.name().to_owned()).collect()
    };
    let without = names("[assets]\n");
    assert!(!without.iter().any(|n| n == "plugins"), "{without:?}");
    let with = names("[assets]\n\n[plugins]\n");
    assert_eq!(with.last().map(String::as_str), Some("plugins"), "{with:?}");
}

#[test]
fn plugins_section_parses_and_refuses_unpinned_git() {
    let (_dir, project) = project_with(
        "[plugins]\n\"acme.hello\" = { path = \"plugins/hello\" }\n\
         \"acme.off\" = { path = \"plugins/off\", enabled = false }\n",
    );
    let plugins = project.unwrap().manifest.plugins.unwrap();
    let ids: Vec<&str> = plugins.keys().map(|id| id.as_str()).collect();
    assert_eq!(ids, ["acme.hello", "acme.off"]);

    let (_dir, project) = project_with(
        "[plugins]\n\"acme.x\" = { git = \"https://e.com/x.git\", branch = \"main\" }\n",
    );
    let err = project.unwrap_err();
    assert!(matches!(err, AppError::Manifest { .. }), "{err}");
    assert!(err.to_string().contains("pin"), "{err}");
}

#[test]
fn manifest_with_plugins_serialises_the_section_and_round_trips() {
    let (_dir, project) = project_with(
        "[project]\nname = \"p\"\n\n[plugins]\n\"acme.hello\" = { path = \"plugins/hello\" }\n\
         \"acme.off\" = { git = \"https://e.com/off.git\", \
         rev = \"0123456789abcdef0123456789abcdef01234567\", enabled = false, \
         license_override = \"demo only\" }\n",
    );
    let manifest = project.unwrap().manifest;
    let text = toml::to_string(&manifest).unwrap();
    for needle in [
        "[plugins",
        "acme.hello",
        "plugins/hello",
        "acme.off",
        "0123456789abcdef0123456789abcdef01234567",
        "enabled = false",
        "license_override = \"demo only\"",
    ] {
        assert!(text.contains(needle), "{needle}: {text}");
    }
    let again: concordia_app::Manifest = toml::from_str(&text).unwrap();
    assert_eq!(again, manifest);
    assert_eq!(again.plugins.as_ref().map(|p| p.len()), Some(2));
}

/// `[scripts] fuel_per_run` and `fuel_per_row` (M21 21.35) default to today's budget, may be
/// raised, and are refused at 0 when the project loads.
#[test]
fn scripts_fuel_is_configurable_and_checked() {
    let (_dir, project) = project_with("[scripts]\n");
    let fuel = project.unwrap().manifest.scripts.unwrap().fuel().unwrap();
    assert_eq!(
        (fuel.per_run, fuel.per_row),
        (10_000_000, 50_000),
        "today's defaults"
    );
    let (_dir, project) = project_with("[scripts]\nfuel_per_run = 80000000\nfuel_per_row = 7\n");
    let fuel = project.unwrap().manifest.scripts.unwrap().fuel().unwrap();
    assert_eq!((fuel.per_run, fuel.per_row), (80_000_000, 7));
    for (bad, key) in [
        ("fuel_per_run = 0", "fuel_per_run"),
        ("fuel_per_row = 0", "fuel_per_row"),
    ] {
        let (_dir, project) = project_with(&format!("[scripts]\n{bad}\n"));
        let err = project.unwrap_err();
        assert!(matches!(err, AppError::Manifest { .. }), "{err}");
        assert!(err.to_string().contains(key), "{err}");
    }
    let (_dir, project) = project_with("[scripts]\nfuel_per_run = -1\n");
    assert!(project.is_err(), "negative fuel doesn't parse");
}

/// `[scripts] memory_mib` (gap 51's companion) defaults to the backend's 64 MiB, may be raised up
/// to WASM's 4 GiB, and is refused outside 1..=4096 when the project loads.
#[test]
fn scripts_memory_cap_is_configurable_and_checked() {
    let (_dir, project) = project_with("[scripts]\n");
    let cap = project
        .unwrap()
        .manifest
        .scripts
        .unwrap()
        .memory_cap()
        .unwrap();
    assert_eq!(cap, 64 << 20, "the default");
    let (_dir, project) = project_with("[scripts]\nmemory_mib = 512\n");
    let cap = project
        .unwrap()
        .manifest
        .scripts
        .unwrap()
        .memory_cap()
        .unwrap();
    assert_eq!(cap, 512 << 20);
    for bad in ["memory_mib = 0", "memory_mib = 4097"] {
        let (_dir, project) = project_with(&format!("[scripts]\n{bad}\n"));
        let err = project.unwrap_err();
        assert!(matches!(err, AppError::Manifest { .. }), "{err}");
        assert!(err.to_string().contains("memory_mib"), "{err}");
    }
}

/// M19 19.1a: the tools join the play-time set at their places, which keeps its order.
#[test]
fn app_adds_the_tools_to_the_runtime_play_set_in_order() {
    let manifest = "[project]\nname = \"t\"\n[assets]\n[studio]\ndir = \"studio\"\n[gen]\n";
    let (dir, project) = project_with(manifest);
    let names =
        |modules: Vec<std::sync::Arc<dyn concordia_api::EngineModule>>| -> Vec<&'static str> {
            modules.iter().map(|m| m.name()).collect()
        };
    let app = names(project.unwrap().modules().unwrap());
    let play = names(
        concordia_runtime::Project::load(dir.path())
            .unwrap()
            .modules()
            .unwrap(),
    );
    for tool in ["import", "translate", "package", "studio", "gen"] {
        assert!(app.contains(&tool), "{tool} missing: {app:?}");
    }
    let assets = app.iter().position(|n| *n == "assets").unwrap();
    assert_eq!(
        &app[assets + 1..assets + 4],
        ["import", "translate", "package"]
    );
    let without_tools: Vec<&str> = app
        .iter()
        .copied()
        .filter(|n| !["import", "translate", "package", "studio", "gen"].contains(n))
        .collect();
    assert_eq!(without_tools, play);
}
