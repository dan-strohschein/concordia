//! `concordia mcp` with Agent Studio: per-agent sessions, server-side scopes, budgets (M3 phase 3.5).

use crate::common;

use common::{Client, call, connect_with, options, text};
use rmcp::model::ClientConfig;
use serde_json::{Value, json};
use std::path::Path;

/// A Studio project (default team, level-designer ×2) with an empty scene open.
async fn studio(dir: &tempfile::TempDir, team_edit: impl Fn(String) -> String) -> Client {
    studio_with(dir, team_edit, |_| {}).await
}

/// [`studio`], with `edit` applied to the project's `studio/` before the server starts.
async fn studio_with(
    dir: &tempfile::TempDir,
    team_edit: impl Fn(String) -> String,
    edit: impl Fn(&Path),
) -> Client {
    concordia_studio::init(dir.path(), Path::new("studio")).unwrap();
    let team = dir.path().join("studio/team.toml");
    std::fs::write(&team, team_edit(std::fs::read_to_string(&team).unwrap())).unwrap();
    edit(&dir.path().join("studio"));
    std::fs::write(
        dir.path().join("concordia.toml"),
        "[input]\nmap = \"input/default.input.ron\"\n\n[physics]\n\n[nav]\n\n[assets]\n\n[anim]\n\n[audio]\n\n[ui]\n\n[render]\n\n[scripts]\n\n[replay]\n\n[gen]\n\n[fracture]\n\n[destruction]\n\n[cloth]\n\n[studio]\n",
    )
    .unwrap();
    // QA injects input, so the project has an input map (2.5b.2a).
    std::fs::create_dir_all(dir.path().join("input")).unwrap();
    let starter = concordia_input::InputMap::starter().to_ron().unwrap();
    std::fs::write(dir.path().join("input/default.input.ron"), starter).unwrap();
    let mut opts = options(dir);
    opts.modules = concordia_app::Project::load(dir.path())
        .unwrap()
        .modules()
        .unwrap();
    opts.studio = Some("studio".into());
    let client = connect_with(opts, ClientConfig::default()).await;
    let scene = call(&client, "scene_new", json!({"path": "scenes/a.scene.ron", "name": "A", "_studio": envelope("level-designer", "s/1")})).await;
    assert_ne!(scene.is_error, Some(true), "{}", text(&scene));
    client
}

fn envelope(role: &str, agent: &str) -> Value {
    json!({"role": role, "agent": agent, "tool_use_id": "t"})
}

fn with(args: Value, role: &str, agent: &str) -> Value {
    let mut args = args;
    args["_studio"] = envelope(role, agent);
    args
}

async fn history(client: &Client) -> Vec<Value> {
    let result = call(client, "txn_history", json!({})).await;
    result.structured_content.unwrap()["entries"]
        .as_array()
        .unwrap()
        .clone()
}

#[tokio::test]
async fn edits_are_attributed_to_the_role_instance_not_the_model_supplied_actor() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let spawn = with(
        json!({"components": {"Name": "Wall"}, "actor": "agent:director"}),
        "level-designer",
        "s/1",
    );
    let result = call(&client, "entity_spawn", spawn).await;
    assert_ne!(result.is_error, Some(true), "{}", text(&result));
    let last = history(&client).await.last().unwrap().clone();
    assert_eq!(last["actor"], "agent:level-designer#1");
}

#[tokio::test]
async fn each_agent_gets_its_own_session_and_instance_number() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let begin = call(
        &client,
        "txn_begin",
        with(json!({"label": "walls"}), "level-designer", "s/1"),
    )
    .await;
    assert_ne!(begin.is_error, Some(true), "{}", text(&begin));
    // A second level designer is #2, in its own session: it can't join #1's transaction.
    let other = call(
        &client,
        "entity_spawn",
        with(
            json!({"components": {"Name": "X"}}),
            "level-designer",
            "s/2",
        ),
    )
    .await;
    assert_eq!(other.is_error, Some(true));
    assert!(text(&other).contains("TxnConflict"), "{}", text(&other));
    assert!(
        text(&other).contains("agent:level-designer#1"),
        "names the holder: {}",
        text(&other)
    );
}

#[tokio::test]
async fn instance_slots_are_capped_at_the_role_count() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    for agent in ["s/1", "s/2"] {
        let ok = call(
            &client,
            "scene_info",
            with(json!({}), "level-designer", agent),
        )
        .await;
        assert_ne!(ok.is_error, Some(true), "{}", text(&ok));
    }
    let third = call(
        &client,
        "scene_info",
        with(json!({}), "level-designer", "s/3"),
    )
    .await;
    assert_eq!(third.is_error, Some(true));
    assert!(text(&third).contains("capacity"), "{}", text(&third));
}

#[tokio::test]
async fn server_rejects_a_tool_outside_the_role_scope_even_without_the_hook() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let forged = call(
        &client,
        "entity_spawn",
        with(json!({"components": {}}), "qa-playtester", "s/9"),
    )
    .await;
    assert_eq!(forged.is_error, Some(true));
    assert!(text(&forged).contains("NotPermitted"), "{}", text(&forged));
}

#[tokio::test]
async fn calls_without_the_studio_envelope_are_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let read = call(&client, "scene_info", json!({})).await;
    assert_ne!(read.is_error, Some(true), "{}", text(&read));
    let write = call(&client, "entity_spawn", json!({"components": {}})).await;
    assert_eq!(write.is_error, Some(true));
    assert!(
        text(&write).contains("hook"),
        "explains the missing hook: {}",
        text(&write)
    );
}

#[tokio::test]
async fn server_rejects_scene_writes_outside_the_role_paths() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let outside = call(
        &client,
        "scene_save",
        with(
            json!({"path": "content/a.scene.ron"}),
            "level-designer",
            "s/1",
        ),
    )
    .await;
    assert_eq!(outside.is_error, Some(true));
    assert!(text(&outside).contains("scenes/**"), "{}", text(&outside));
    let inside = call(
        &client,
        "scene_save",
        with(
            json!({"path": "scenes/b.scene.ron"}),
            "level-designer",
            "s/1",
        ),
    )
    .await;
    assert_ne!(inside.is_error, Some(true), "{}", text(&inside));
}

#[tokio::test]
async fn server_rejects_material_writes_outside_the_role_paths() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let material = json!({"nodes": {"surface": {"Slab": {"roughness": 0.4}}}, "root": "surface"});
    for path in [
        "scenes/x.material.ron",
        "studio/agents/x.material.ron",
        "assets/x.material.ron",
    ] {
        let outside = call(
            &client,
            "material_set",
            with(
                json!({"path": path, "material": material}),
                "tech-artist",
                "s/2",
            ),
        )
        .await;
        assert_eq!(outside.is_error, Some(true), "{path}: {}", text(&outside));
        assert!(!dir.path().join(path).exists(), "{path} was not written");
    }
    let inside = call(
        &client,
        "material_set",
        with(
            json!({"path": "assets/materials/x.material.ron", "material": material}),
            "tech-artist",
            "s/2",
        ),
    )
    .await;
    assert_ne!(inside.is_error, Some(true), "{}", text(&inside));
}

/// `gen.run` writes a file, so the server holds it to the role's write paths like a scene or a
/// material (M3 3.7a): a tech artist given `gen_run` may generate into its texture folder, not
/// into `scripts/` or `studio/`, and may run only Blender scripts it may write (3.7c).
#[tokio::test]
async fn server_rejects_generated_files_outside_the_role_paths() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio_with(
        &dir,
        |t| t,
        |studio| {
            let file = studio.join("agents/tech-artist.md");
            let text = std::fs::read_to_string(&file).unwrap();
            std::fs::write(
                &file,
                text.replacen("mcp_tools: [", "mcp_tools: [\"gen_run\", ", 1),
            )
            .unwrap();
        },
    )
    .await;
    let mesh = |path: &str| json!({"provider": "mesh", "request": {"Box": {"size": [1.0, 1.0, 1.0]}}, "path": path});
    for path in ["scripts/x.glb", "studio/x.glb"] {
        let outside = call(&client, "gen_run", with(mesh(path), "tech-artist", "s/2")).await;
        assert_eq!(outside.is_error, Some(true), "{path}: {}", text(&outside));
        assert!(!dir.path().join(path).exists(), "{path} was not written");
    }
    let inside = call(
        &client,
        "gen_run",
        with(mesh("assets/textures/x.glb"), "tech-artist", "s/2"),
    )
    .await;
    assert_ne!(inside.is_error, Some(true), "{}", text(&inside));
    // A Blender script runs as the role's own code, so it must be inside the role's write
    // paths too (3.7c): one in scripts/ is refused before Blender starts.
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(dir.path().join("scripts/build.py"), "import bpy\n").unwrap();
    let foreign = call(
        &client,
        "gen_run",
        with(
            json!({"provider": "blender", "request": {"script": "scripts/build.py"}, "path": "assets/textures/b.glb"}),
            "tech-artist",
            "s/2",
        ),
    )
    .await;
    assert_eq!(foreign.is_error, Some(true), "{}", text(&foreign));
    assert!(
        text(&foreign).contains("scripts/build.py"),
        "{}",
        text(&foreign)
    );
}

#[tokio::test]
async fn human_actors_are_still_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let result = call(
        &client,
        "scene_info",
        with(json!({"actor": "human:me"}), "level-designer", "s/1"),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
}

#[tokio::test]
async fn per_task_mutation_budget_exhaustion_blocks_the_task() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| {
        t.replace("max_mutations_per_task = 200", "max_mutations_per_task = 2")
    })
    .await;
    let created = call(
        &client,
        "task_create",
        with(
            json!({"title": "Walls", "role": "level-designer"}),
            "director",
            "s/main",
        ),
    )
    .await;
    assert_ne!(created.is_error, Some(true), "{}", text(&created));
    call(
        &client,
        "task_claim",
        with(json!({"id": "T-0001"}), "level-designer", "s/1"),
    )
    .await;
    for i in 0..2 {
        let ok = call(
            &client,
            "entity_spawn",
            with(
                json!({"components": {"Name": format!("W{i}")}}),
                "level-designer",
                "s/1",
            ),
        )
        .await;
        assert_ne!(ok.is_error, Some(true), "{}", text(&ok));
    }
    let over = call(
        &client,
        "entity_spawn",
        with(json!({"components": {}}), "level-designer", "s/1"),
    )
    .await;
    assert_eq!(over.is_error, Some(true));
    assert!(text(&over).contains("budget"), "{}", text(&over));
    let task = call(
        &client,
        "task_get",
        with(json!({"id": "T-0001"}), "director", "s/main"),
    )
    .await;
    let task = task.structured_content.unwrap();
    assert_eq!(task["task"]["status"], "blocked");
    assert_eq!(task["task"]["assignee"], "human:local");
}

#[tokio::test]
async fn server_holds_the_animator_to_its_paths() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fbx/skinned.fbx");
    for at in ["assets/models/hero.fbx", "content/hero.fbx"] {
        std::fs::create_dir_all(dir.path().join(at).parent().unwrap()).unwrap();
        std::fs::copy(&fixture, dir.path().join(at)).unwrap();
    }
    let animator = |args: Value| with(args, "animator", "s/7");
    // Importing writes only the model's sidecar, which the animator may write (clip events).
    let model = call(
        &client,
        "asset_import",
        animator(json!({"path": "assets/models/hero.fbx"})),
    )
    .await;
    assert_ne!(model.is_error, Some(true), "{}", text(&model));
    assert!(
        dir.path()
            .join("assets/models/hero.fbx.import.ron")
            .is_file()
    );
    let outside = call(
        &client,
        "asset_import",
        animator(json!({"path": "content/hero.fbx"})),
    )
    .await;
    assert_eq!(outside.is_error, Some(true), "{}", text(&outside));
    assert!(
        text(&outside).contains("assets/anim/**"),
        "{}",
        text(&outside)
    );
    assert!(!dir.path().join("content/hero.fbx.import.ron").exists());
    // Another role still needs the model's folder: the tech artist may not import it.
    let artist = call(
        &client,
        "asset_import",
        with(
            json!({"path": "assets/models/hero.fbx"}),
            "tech-artist",
            "s/2",
        ),
    )
    .await;
    assert_eq!(artist.is_error, Some(true), "{}", text(&artist));

    // Previews live under assets/anim/; game scenes are the level designer's.
    let preview = call(
        &client,
        "scene_new",
        animator(json!({"path": "assets/anim/previews/hero.scene.ron", "name": "Hero preview"})),
    )
    .await;
    assert_ne!(preview.is_error, Some(true), "{}", text(&preview));
    let saved = call(&client, "scene_save", animator(json!({}))).await;
    assert_ne!(saved.is_error, Some(true), "{}", text(&saved));
    assert!(
        dir.path()
            .join("assets/anim/previews/hero.scene.ron")
            .is_file()
    );
    for path in ["scenes/hero.scene.ron", "assets/models/hero.scene.ron"] {
        let game = call(&client, "scene_save", animator(json!({"path": path}))).await;
        assert_eq!(game.is_error, Some(true), "{path}: {}", text(&game));
        assert!(!dir.path().join(path).exists(), "{path}");
    }
    let material = call(
        &client,
        "material_set",
        animator(json!({"path": "assets/anim/x.material.ron", "material": {"nodes": {"s": {"Slab": {}}}, "root": "s"}})),
    )
    .await;
    assert_eq!(material.is_error, Some(true));
    assert!(
        text(&material).contains("NotPermitted"),
        "{}",
        text(&material)
    );
}

#[tokio::test]
async fn tech_artist_saves_the_scene_it_assigned_materials_in() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    // Scenes are shared (studio/team.toml): the level designer edits them but doesn't own them alone.
    let saved = call(&client, "scene_save", with(json!({}), "tech-artist", "s/2")).await;
    assert_ne!(saved.is_error, Some(true), "{}", text(&saved));
    assert!(dir.path().join("scenes/a.scene.ron").is_file());
    let elsewhere = call(
        &client,
        "scene_save",
        with(json!({"path": "content/a.scene.ron"}), "tech-artist", "s/2"),
    )
    .await;
    assert_eq!(elsewhere.is_error, Some(true), "{}", text(&elsewhere));
}

#[tokio::test]
async fn server_holds_the_audio_roles_to_their_paths() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let wav = |at: &str| {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let path = dir.path().join(at);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..480 {
            w.write_sample(8192i16).unwrap();
        }
        w.finalize().unwrap();
    };
    for at in [
        "assets/sfx/hit.wav",
        "assets/music/theme.wav",
        "content/hit.wav",
    ] {
        wav(at);
    }
    let designer = |args: Value| with(args, "sound-designer", "s/11");
    let composer = |args: Value| with(args, "composer", "s/12");
    let ok = |r: &rmcp::model::CallToolResult| assert_ne!(r.is_error, Some(true), "{}", text(r));
    let refused =
        |r: &rmcp::model::CallToolResult| assert_eq!(r.is_error, Some(true), "{}", text(r));
    ok(&call(
        &client,
        "asset_import",
        designer(json!({"path": "assets/sfx/hit.wav"})),
    )
    .await);
    refused(
        &call(
            &client,
            "asset_import",
            designer(json!({"path": "assets/music/theme.wav"})),
        )
        .await,
    );
    refused(
        &call(
            &client,
            "asset_import",
            designer(json!({"path": "content/hit.wav"})),
        )
        .await,
    );
    ok(&call(
        &client,
        "asset_import",
        composer(json!({"path": "assets/music/theme.wav"})),
    )
    .await);
    refused(
        &call(
            &client,
            "asset_import",
            composer(json!({"path": "assets/sfx/hit.wav"})),
        )
        .await,
    );
    // Listening can write a WAV, so it is held to the same paths.
    ok(&call(
        &client,
        "audio_render",
        designer(json!({"path": "assets/sfx/checks/play.wav"})),
    )
    .await);
    refused(
        &call(
            &client,
            "audio_render",
            designer(json!({"path": "assets/music/play.wav"})),
        )
        .await,
    );
    ok(&call(
        &client,
        "audio_buses",
        composer(json!({"set": [{"name": "Music", "gain_db": -3.0}]})),
    )
    .await);
    // Neither role may reach outside its scope.
    refused(&call(&client, "nav_build", designer(json!({}))).await);
    refused(&call(&client, "audio_inspect", composer(json!({}))).await);
}

#[tokio::test]
async fn server_holds_the_ui_designer_to_its_paths() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let font = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../concordia-ui/fonts/NotoSansMono-Regular.ttf");
    for at in ["assets/fonts/mono.ttf", "assets/sfx/mono.ttf"] {
        let to = dir.path().join(at);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(&font, to).unwrap();
    }
    let designer = |args: Value| with(args, "ui-ux", "s/13");
    let ok = |r: &rmcp::model::CallToolResult| assert_ne!(r.is_error, Some(true), "{}", text(r));
    let refused =
        |r: &rmcp::model::CallToolResult| assert_eq!(r.is_error, Some(true), "{}", text(r));
    ok(&call(
        &client,
        "asset_import",
        designer(json!({"path": "assets/fonts/mono.ttf"})),
    )
    .await);
    refused(
        &call(
            &client,
            "asset_import",
            designer(json!({"path": "assets/sfx/mono.ttf"})),
        )
        .await,
    );
    ok(&call(&client, "ui_inspect", designer(json!({}))).await);
}

/// M8 8.10b: fracture recipes, garments, body proxies and exported caches are files, so the
/// server holds their writes to the role's paths like scenes and materials. Inside the paths
/// a call reaches its method (and fails there, on the made-up mesh or the missing file).
#[tokio::test]
async fn server_holds_the_tech_artist_to_its_breakable_garment_and_cache_paths() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let mesh = "asset:0190a2b4-0000-7000-8000-0000000000f1#mesh/Mesh/0";
    let fracture =
        |path: &str| json!({"mesh": mesh, "pattern": {"Uniform": {"cells": 4}}, "path": path});
    let garment = |path: &str| json!({"mesh": mesh, "path": path});
    let map = |path: &str| json!({"path": path, "map": "max_distance", "value": {"Uniform": 0.1}});
    let proxies = |path: &str| json!({"skin": "asset:0190a2b4-0000-7000-8000-0000000000f1#skin/Body", "meshes": [mesh], "path": path});
    let export = |recipe: &str, path: &str| json!({"recipe": recipe, "name": "fall", "path": path});
    let cases = [
        (
            "fracture_generate",
            fracture("assets/wall.breakable.ron"),
            fracture("breakables/wall.breakable.ron"),
        ),
        (
            "cloth_create",
            garment("assets/cape.garment.ron"),
            garment("garments/cape.garment.ron"),
        ),
        (
            "cloth_set_map",
            map("assets/cape.garment.ron"),
            map("garments/cape.garment.ron"),
        ),
        (
            "cloth_proxies",
            proxies("assets/body.proxies.ron"),
            proxies("garments/body.proxies.ron"),
        ),
        (
            "destruction_export",
            export("breakables/wall.breakable.ron", "assets/fall.dcache"),
            export("breakables/wall.breakable.ron", "caches/fall.dcache"),
        ),
        (
            "destruction_export",
            export("scenes/wall.breakable.ron", "caches/fall.dcache"),
            export("breakables/wall.breakable.ron", "caches/fall.dcache"),
        ),
    ];
    let artist = |args: Value| with(args, "tech-artist", "s/2");
    for (tool, outside, inside) in cases {
        let refused = call(&client, tool, artist(outside.clone())).await;
        assert_eq!(refused.is_error, Some(true), "{tool} {outside}");
        assert!(
            text(&refused).contains("NotPermitted"),
            "{tool} {outside}: {}",
            text(&refused)
        );
        let reached = call(&client, tool, artist(inside.clone())).await;
        assert!(
            !text(&reached).contains("NotPermitted"),
            "{tool} {inside}: {}",
            text(&reached)
        );
    }
    // The level designer reads recipes and breaks them in play, but never cuts one.
    let designer = |args: Value| with(args, "level-designer", "s/1");
    let cut = call(
        &client,
        "fracture_generate",
        designer(fracture("breakables/wall.breakable.ron")),
    )
    .await;
    assert!(text(&cut).contains("NotPermitted"), "{}", text(&cut));
    let read = call(
        &client,
        "fracture_inspect",
        designer(json!({"path": "breakables/wall.breakable.ron"})),
    )
    .await;
    assert!(!text(&read).contains("NotPermitted"), "{}", text(&read));
}

/// The tech artist's `capture_screenshot` of `mode` (its image content as JSON), or `None` when
/// there is no GPU.
async fn artist_shot(client: &Client, mode: &str) -> Option<String> {
    let args = json!({"width": 96, "height": 64, "view_mode": mode});
    let result = call(
        client,
        "capture_screenshot",
        with(args, "tech-artist", "s/1"),
    )
    .await;
    if result.is_error == Some(true) {
        let gpu_missing = text(&result).contains("GpuUnavailable");
        assert!(gpu_missing, "capture failed: {}", text(&result));
        return None;
    }
    Some(serde_json::to_value(&result).unwrap()["content"].to_string())
}

/// The tech artist's `render_stats` `frame.gi`.
async fn artist_gi(client: &Client) -> Value {
    let result = call(
        client,
        "render_stats",
        with(json!({}), "tech-artist", "s/1"),
    )
    .await;
    assert_ne!(result.is_error, Some(true), "{}", text(&result));
    result.structured_content.unwrap()["frame"]["gi"].clone()
}

/// M9 9.9b, the deterministic agent-gate step: the tech artist, through its own scope, switches GI
/// to Photon at a tier, looks at GI's views, reads GI's report and passes, and has a bad tier
/// refused naming the field.
#[tokio::test]
async fn tech_artist_can_tune_gi_over_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let artist = |args: Value| with(args, "tech-artist", "s/1");
    // The level designer lays out the scene; the tech artist only tunes how it is lit.
    for (template, at) in [
        ("Cube", [0.0, 0.5, 0.0]),
        ("Directional Light", [0.0, 3.0, 0.0]),
        ("Camera", [0.0, 1.5, 4.0]),
    ] {
        let args = json!({"template": template, "translation": at});
        let made = call(
            &client,
            "entity_create",
            with(args, "level-designer", "s/1"),
        )
        .await;
        assert_ne!(made.is_error, Some(true), "{}", text(&made));
    }
    let bad = json!({"technique": "photon", "tier": "ultra"});
    let bad = call(&client, "render_set_gi", artist(bad)).await;
    assert_eq!(bad.is_error, Some(true));
    assert!(
        text(&bad).contains("tier"),
        "names the field: {}",
        text(&bad)
    );
    let medium = json!({"technique": "photon", "tier": "medium"});
    let set = call(&client, "render_set_gi", artist(medium)).await;
    assert_ne!(set.is_error, Some(true), "{}", text(&set));
    assert_eq!(set.structured_content.unwrap()["tier"], "medium");
    let Some(lit) = artist_shot(&client, "lit").await else {
        return;
    };
    let gi = artist_gi(&client).await;
    assert_eq!(gi["technique"], "photon", "{gi}");
    assert_eq!(gi["tier"], "medium", "{gi}");
    assert_eq!(gi["ray_queries"], false, "medium traces the field: {gi}");
    let passes = gi["passes"].to_string();
    for pass in ["gi.sdf", "gi.card_light", "gi.gather"] {
        assert!(passes.contains(pass), "{pass}: {gi}");
    }
    assert!(
        !passes.contains("gi.reflect"),
        "medium: no traced reflections: {gi}"
    );
    assert!(gi["photon"]["cards"].as_u64().unwrap_or(0) > 0, "{gi}");
    for mode in ["gi_only", "surface_cache", "cards", "distance_fields"] {
        let view = artist_shot(&client, mode).await.expect("lit rendered");
        assert_ne!(view, lit, "{mode} differs from lit");
    }
    // The last capture was one of Photon's own views, which adds its pass.
    let gi = artist_gi(&client).await;
    assert!(gi["passes"].to_string().contains("gi.view"), "{gi}");
    let epic = json!({"technique": "photon", "tier": "epic"});
    let set = call(&client, "render_set_gi", artist(epic)).await;
    assert_ne!(set.is_error, Some(true), "{}", text(&set));
    artist_shot(&client, "lit").await.expect("lit rendered");
    let gi = artist_gi(&client).await;
    assert_eq!(gi["requested_tier"], "epic", "{gi}");
    let why = gi["tier_reason"].as_str().unwrap_or_default();
    assert!(why.contains("hit shading"), "{gi}");
}
