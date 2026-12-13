//! `concordia mcp` with Agent Studio: per-agent sessions, server-side scopes, budgets (M3 phase 3.5).

use crate::common;

use common::{Client, call, connect_with, options, text};
use concordia_mcp::Options;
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
    studio_client(studio_options(dir, team_edit, edit)).await
}

/// The Studio project's server options (the project's modules, Studio on).
fn studio_options(
    dir: &tempfile::TempDir,
    team_edit: impl Fn(String) -> String,
    edit: impl Fn(&Path),
) -> Options {
    concordia_studio::init(dir.path(), Path::new("studio")).unwrap();
    let team = dir.path().join("studio/team.toml");
    std::fs::write(&team, team_edit(std::fs::read_to_string(&team).unwrap())).unwrap();
    edit(&dir.path().join("studio"));
    std::fs::write(
        dir.path().join("concordia.toml"),
        "[input]\nmap = \"input/default.input.ron\"\n\n[physics]\n\n[nav]\n\n[assets]\n\n[anim]\n\n[rig]\n\n[audio]\n\n[ui]\n\n[render]\n\n[scripts]\n\n[replay]\n\n[gen]\n\n[fracture]\n\n[destruction]\n\n[cloth]\n\n[vfx]\n\n[net]\n\n[studio]\n",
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
    opts
}

/// Connects to a Studio server and opens an empty scene as a level designer.
async fn studio_client(opts: Options) -> Client {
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

/// The m9-photon example the post test tunes, and its camera's id.
const PHOTON_EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/m9-photon");
const DARK_ROOM_CAMERA: &str = "01a225f1-8405-71d2-b01e-d6fedcd184df";

/// Copies the m9-photon dark room and its materials into the project above `studio`.
fn copy_dark_room(studio: &Path) {
    let root = studio.parent().unwrap();
    let from = Path::new(PHOTON_EXAMPLE);
    std::fs::create_dir_all(root.join("scenes")).unwrap();
    std::fs::copy(
        from.join("scenes/dark_room.scene.ron"),
        root.join("scenes/dark_room.scene.ron"),
    )
    .unwrap();
    std::fs::create_dir_all(root.join("materials")).unwrap();
    for entry in std::fs::read_dir(from.join("materials")).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(
            &path,
            root.join("materials").join(path.file_name().unwrap()),
        )
        .unwrap();
    }
}

/// The tech artist's `component_get` of the dark room camera.
async fn artist_camera(client: &Client) -> Value {
    let args = json!({"entity": DARK_ROOM_CAMERA, "component": "Camera"});
    let got = call(client, "component_get", with(args, "tech-artist", "s/1")).await;
    assert_ne!(got.is_error, Some(true), "{}", text(&got));
    got.structured_content.unwrap()["value"].clone()
}

/// The tech artist's `component_patch` of the dark room camera.
async fn artist_patch(client: &Client, patch: Value) -> rmcp::model::CallToolResult {
    let args = json!({"entity": DARK_ROOM_CAMERA, "component": "Camera", "patch": patch});
    call(client, "component_patch", with(args, "tech-artist", "s/1")).await
}

/// The tech artist's `render_stats` `frame.post` (16.7a's block, required).
async fn artist_post(client: &Client) -> Value {
    let result = call(
        client,
        "render_stats",
        with(json!({}), "tech-artist", "s/1"),
    )
    .await;
    assert_ne!(result.is_error, Some(true), "{}", text(&result));
    let frame = result.structured_content.unwrap()["frame"].clone();
    assert!(frame.is_object(), "a frame was drawn: {frame}");
    let post = frame["post"].clone();
    assert!(post.is_object(), "render_stats has the post block: {frame}");
    post
}

/// M16 16.7b, the deterministic agent-gate step: through its own scope and the
/// `concordia-tune-post` skill's calls, the tech artist opens an m9-photon scene, reads the
/// camera's post settings, has a bad value refused naming the field, turns bloom on and sets
/// auto-exposure in one transaction, reads `render_stats`' post block, and undoes it.
#[tokio::test]
async fn tech_artist_can_tune_post_over_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio_with(&dir, |t| t, copy_dark_room).await;
    let artist = |args: Value| with(args, "tech-artist", "s/1");
    let open = json!({"path": "scenes/dark_room.scene.ron"});
    let opened = call(&client, "scene_open", artist(open)).await;
    assert_ne!(opened.is_error, Some(true), "{}", text(&opened));
    // The dark room is a showcase scene: since M16's gate (16.8) it takes the camera defaults,
    // bloom and auto-exposure on.
    let before = artist_camera(&client).await;
    let defaults = serde_json::to_value(concordia_render::Camera::default()).unwrap();
    assert_eq!(
        before["bloom"], defaults["bloom"],
        "default bloom: {before}"
    );
    assert_eq!(before["exposure"], defaults["exposure"], "{before}");
    assert!(before["exposure"]["mode"]["Auto"].is_object(), "{before}");

    let bad = artist_patch(&client, json!({"bloom": {"intensity": 2.0}})).await;
    assert_eq!(bad.is_error, Some(true), "intensity is 0..1");
    assert!(
        text(&bad).contains("intensity"),
        "names the field: {}",
        text(&bad)
    );

    let begin = json!({"label": "post: bloom and auto-exposure"});
    let begun = call(&client, "txn_begin", artist(begin)).await;
    assert_ne!(begun.is_error, Some(true), "{}", text(&begun));
    let txn = begun.structured_content.unwrap()["txn"].clone();
    let bloom = json!({"bloom": {"intensity": 0.25, "threshold": 0.0}});
    let set = artist_patch(&client, bloom).await;
    assert_ne!(set.is_error, Some(true), "{}", text(&set));
    let auto = json!({"exposure": {"mode": {"Auto": {"low_percent": 80.0, "high_percent": 95.0}}, "compensation": 0.5}});
    let set = artist_patch(&client, auto).await;
    assert_ne!(set.is_error, Some(true), "{}", text(&set));
    let committed = call(&client, "txn_commit", artist(json!({"txn": txn}))).await;
    assert_ne!(committed.is_error, Some(true), "{}", text(&committed));

    let tuned = artist_camera(&client).await;
    assert_eq!(tuned["bloom"]["intensity"], 0.25, "{tuned}");
    let auto = &tuned["exposure"]["mode"]["Auto"];
    assert_eq!(auto["low_percent"], 80.0, "{tuned}");
    assert_eq!(auto["high_percent"], 95.0, "{tuned}");
    assert_eq!(
        auto["min_ev100"], -4.0,
        "the rest keep their defaults: {tuned}"
    );
    assert_eq!(tuned["exposure"]["compensation"], 0.5, "{tuned}");

    let drew = artist_shot(&client, "lit").await.is_some();
    let required = ["CONCORDIA_REQUIRE_GPU", "CONCORDIA_REQUIRE_VULKAN"]
        .iter()
        .any(|v| std::env::var(v).as_deref() == Ok("1"));
    assert!(
        drew || !required,
        "a GPU is required but the capture didn't draw"
    );
    if drew {
        let post = artist_post(&client).await;
        assert_eq!(post["bloom"]["on"], true, "{post}");
        assert_eq!(post["bloom"]["settings"]["intensity"], 0.25, "{post}");
        assert_eq!(post["exposure"]["mode"], "auto", "{post}");
        assert_eq!(post["line_ms"], 0.8, "{post}");
        for view in ["bloom", "coc", "exposure_histogram"] {
            artist_shot(&client, view)
                .await
                .unwrap_or_else(|| panic!("the {view} view rendered"));
        }
    }

    let undone = call(&client, "txn_undo", artist(json!({}))).await;
    assert_ne!(undone.is_error, Some(true), "{}", text(&undone));
    let label = undone.structured_content.unwrap()["label"].clone();
    assert_eq!(label, "post: bloom and auto-exposure");
    let after = artist_camera(&client).await;
    assert_eq!(after["bloom"], before["bloom"], "{after}");
    assert_eq!(after["exposure"], before["exposure"], "{after}");
    if drew {
        artist_shot(&client, "lit").await.expect("lit rendered");
        let post = artist_post(&client).await;
        assert_eq!(post["bloom"]["settings"], defaults["bloom"], "{post}");
    }
}

/// The pickup sparkle the VFX artist writes in [`vfx_artist_can_author_and_measure_over_mcp`]:
/// built-in modules only, the default material, additive and unlit.
const SPARKLE: &str = r#"Effect(
    version: 1,
    emitters: {
        "sparkle": (
            capacity: 128,
            bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 2.0, 1.0)),
            spawn: [Rate(per_second: Lit(F32(60.0)))],
            spawn_stack: [
                (module: "builtin:vfx-module/spawn_sphere", args: { "radius": Lit(F32(0.3)) }),
                (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(0.6)), "longest": Lit(F32(1.0)) }),
                (module: "builtin:vfx-module/init_velocity_cone", args: { "slowest": Lit(F32(0.3)), "fastest": Lit(F32(0.8)) }),
            ],
            update_stack: [
                (module: "builtin:vfx-module/gravity", args: { "acceleration": Lit(Float3((0.0, 0.5, 0.0))) }),
                (module: "builtin:vfx-module/color_over_life", args: { "start": Lit(Float4((1.0, 0.9, 0.4, 1.0))), "end": Lit(Float4((1.0, 0.6, 0.1, 0.0))) }),
                (module: "builtin:vfx-module/size_over_life", args: { "start": Lit(Float2((0.12, 0.12))), "end": Lit(Float2((0.02, 0.02))) }),
                (module: "builtin:vfx-module/kill_by_age"),
            ],
            renderers: [Sprite(material: "builtin:material/default", blend: Additive, lighting: Unlit, facing: Camera, sort: None)],
        ),
    },
)"#;

/// The JSON a successful call returned.
fn ok_json(result: &rmcp::model::CallToolResult, what: &str) -> Value {
    assert_ne!(result.is_error, Some(true), "{what}: {}", text(result));
    result
        .structured_content
        .clone()
        .unwrap_or_else(|| serde_json::from_str(&text(result)).unwrap())
}

/// M11 11.12, the deterministic agent-gate step: through its own scope, the VFX artist writes an
/// effect, fixes it until `vfx_validate` passes, imports it, builds a test scene that plays it,
/// steps and captures the play world, and reads its counts from `vfx_stats`; the server holds it
/// to its paths and tools.
#[tokio::test]
async fn vfx_artist_can_author_and_measure_over_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let artist = |args: Value| with(args, "vfx-artist", "s/5");
    let file = dir.path().join("assets/vfx/pickup_sparkle.vfx.ron");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let validate = json!({"path": "assets/vfx/pickup_sparkle.vfx.ron"});

    // A typo is a result naming the fix, not an error.
    std::fs::write(&file, SPARKLE.replace("\"slowest\"", "\"slowst\"")).unwrap();
    let broken = call(&client, "vfx_validate", artist(validate.clone())).await;
    let broken = ok_json(&broken, "vfx_validate");
    assert_eq!(broken["ok"], false, "{broken}");
    assert!(
        broken["diagnostics"].to_string().contains("slowest"),
        "the diagnostic suggests the real name: {broken}"
    );
    std::fs::write(&file, SPARKLE).unwrap();
    let fixed = call(&client, "vfx_validate", artist(validate)).await;
    let fixed = ok_json(&fixed, "vfx_validate");
    assert_eq!(fixed["ok"], true, "{fixed:#}");
    assert_eq!(fixed["emitters"][0]["name"], "sparkle", "{fixed}");
    let imported = call(
        &client,
        "asset_import",
        artist(json!({"path": "assets/vfx/pickup_sparkle.vfx.ron"})),
    )
    .await;
    let id = ok_json(&imported, "asset_import")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let effect = format!("asset:{id}");

    // A test scene: ground, light and camera, and the pickup playing the effect.
    let made = call(
        &client,
        "scene_new",
        artist(json!({"path": "scenes/pickup.scene.ron", "name": "Pickup"})),
    )
    .await;
    ok_json(&made, "scene_new");
    let begun = call(
        &client,
        "txn_begin",
        artist(json!({"label": "Place the pickup sparkle"})),
    )
    .await;
    let txn = ok_json(&begun, "txn_begin")["txn"].clone();
    for (template, at) in [
        ("Plane", [0.0, 0.0, 0.0]),
        ("Directional Light", [0.0, 4.0, 0.0]),
        ("Camera", [0.0, 1.0, 10.0]),
    ] {
        let args = json!({"template": template, "translation": at});
        ok_json(
            &call(&client, "entity_create", artist(args)).await,
            template,
        );
    }
    let spawned = call(
        &client,
        "entity_spawn",
        artist(json!({"components": {
            "Name": "Pickup",
            "Transform": {"translation": [0.0, 1.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "VfxEffect": {"effect": effect},
        }})),
    )
    .await;
    let pickup = ok_json(&spawned, "entity_spawn")["id"].clone();
    let committed = call(&client, "txn_commit", artist(json!({"txn": txn}))).await;
    ok_json(&committed, "txn_commit");
    let patched = call(
        &client,
        "component_patch",
        artist(json!({"entity": pickup, "component": "VfxEffect", "patch": {"seed": 7}})),
    )
    .await;
    ok_json(&patched, "component_patch");
    ok_json(
        &call(&client, "scene_save", artist(json!({}))).await,
        "scene_save",
    );
    assert!(dir.path().join("scenes/pickup.scene.ron").is_file());
    let rows = call(
        &client,
        "query_run",
        artist(json!({"with": ["VfxEffect"], "select": ["VfxEffect"], "world": "edit"})),
    )
    .await;
    let rows = ok_json(&rows, "query_run");
    assert_eq!(
        rows["rows"][0]["components"]["VfxEffect"]["effect"], effect,
        "{rows}"
    );

    // Its paths and tools hold: no materials, no goldens.
    let material = call(
        &client,
        "material_set",
        artist(json!({"path": "assets/vfx/glow.material.ron", "material": {"nodes": {"s": {"Slab": {}}}, "root": "s"}})),
    )
    .await;
    assert!(
        text(&material).contains("NotPermitted"),
        "{}",
        text(&material)
    );
    let golden = call(
        &client,
        "scene_save",
        artist(json!({"path": "tests/golden/m11_sparx/pickup.scene.ron"})),
    )
    .await;
    assert_eq!(golden.is_error, Some(true), "{}", text(&golden));

    // Play: a tick and a frame at a time; counts arrive two frames late.
    let mut stats = Value::Null;
    for _ in 0..8 {
        ok_json(
            &call(&client, "sim_step", artist(json!({"ticks": 1}))).await,
            "sim_step",
        );
        let shot = json!({"width": 96, "height": 54, "world": "play", "ui": false});
        let shot = call(&client, "capture_screenshot", artist(shot)).await;
        if shot.is_error == Some(true) {
            assert!(
                text(&shot).contains("GpuUnavailable"),
                "capture failed: {}",
                text(&shot)
            );
            return;
        }
        let read = call(&client, "vfx_stats", artist(json!({"effect": effect}))).await;
        stats = ok_json(&read, "vfx_stats");
    }
    assert!(stats["counts_frame"].is_u64(), "{stats:#}");
    let emitter = &stats["instances"][0]["emitters"][0];
    assert_eq!(emitter["name"], "sparkle", "{stats:#}");
    assert!(
        emitter["alive"].as_u64().is_some_and(|n| n > 0),
        "{stats:#}"
    );
    assert_eq!(emitter["capacity"], 128, "{stats:#}");
    assert_eq!(emitter["dropped"], 0, "{stats:#}");
    println!(
        "vfx-artist: {} alive, frame {}, gpu_us {}",
        emitter["alive"], stats["counts_frame"], stats["gpu_us"]
    );
    ok_json(
        &call(&client, "sim_stop", artist(json!({}))).await,
        "sim_stop",
    );
}

/// The mannequin's model, as its committed sidecar names it (12.0a).
const MANNEQUIN: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb";

/// The left leg's two-bone IK, built from no file: a foot target at the rest foot and a knee pole
/// in front of the knee.
fn mannequin_leg_ik() -> Value {
    json!([
        {"AddControl": {"name": "foot_ik", "control": {"value": "Vec3", "space": "Root",
            "initial": {"Vec3": [0.1, 0.08, 0.0]}, "shape": {"kind": "Box", "size": 0.1, "color": [0.1, 0.6, 1.0]}}}},
        {"AddControl": {"name": "knee_pole", "control": {"value": "Vec3", "space": "Root",
            "initial": {"Vec3": [0.1, 0.5, 0.6]}}}},
        {"AddUnit": {"name": "leg_l", "unit": {"TwoBoneIk": {
            "root": "thigh_l", "mid": "shin_l", "tip": "foot_l",
            "target": {"Control": "foot_ik"}, "pole": {"Control": "knee_pole"},
            "max_stretch": {"Lit": {"F32": 1.0}}, "weight": {"Lit": {"F32": 1.0}}}}}},
        {"SetEvent": {"event": "Forward", "units": ["leg_l"]}},
    ])
}

/// A bone's world translation in a `rig_evaluate` result.
fn evaluated_world(result: &Value, bone: &str) -> [f32; 3] {
    let bone = result["bones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == bone)
        .unwrap_or_else(|| panic!("no {bone} in {result}"));
    serde_json::from_value(bone["world"]["translation"].clone()).unwrap()
}

/// M12 12.14, the deterministic agent-gate step: through its own scope, the animator builds the
/// mannequin's leg IK from no file, validates and imports it, puts it on a character in its preview
/// scene, keys a step, previews and measures a frame, bakes the step to bones and undoes the bake;
/// every edit is journaled with its actor, and the server holds it to its paths.
#[tokio::test]
async fn animator_can_rig_and_key_over_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let client = studio(&dir, |t| t).await;
    let animator = |args: Value| with(args, "animator", "s/7");
    // The modeler brings the mannequin (12.0a's fixture); the animator rigs and animates it.
    let from =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/m12-rig/assets/characters");
    std::fs::create_dir_all(dir.path().join("assets/models")).unwrap();
    for file in ["mannequin.glb", "mannequin.glb.import.ron"] {
        std::fs::copy(from.join(file), dir.path().join("assets/models").join(file)).unwrap();
    }
    let model = call(
        &client,
        "asset_import",
        with(
            json!({"path": "assets/models/mannequin.glb"}),
            "modeler",
            "s/3",
        ),
    )
    .await;
    assert_eq!(ok_json(&model, "asset_import")["id"], &MANNEQUIN[6..]);
    let skin = format!("{MANNEQUIN}#skin/0");

    // Its preview scene first (rig and clip edits are journaled in the open scene).
    let made = call(
        &client,
        "scene_new",
        animator(json!({"path": "assets/anim/previews/mannequin.scene.ron", "name": "Mannequin preview"})),
    )
    .await;
    ok_json(&made, "scene_new");

    // Build the leg IK from no file, check it, import it.
    const RIG: &str = "assets/anim/rigs/mannequin_legs.rig.ron";
    let built = call(
        &client,
        "rig_apply",
        animator(json!({"path": RIG, "skeleton": skin, "edits": mannequin_leg_ik()})),
    )
    .await;
    let built = ok_json(&built, "rig_apply");
    assert_eq!(
        (built["ok"].clone(), built["written"].clone()),
        (json!(true), json!(true)),
        "{built:#}"
    );
    let checked = ok_json(
        &call(&client, "rig_validate", animator(json!({"path": RIG}))).await,
        "rig_validate",
    );
    assert_eq!(checked["ok"], true, "{checked:#}");
    let rig = ok_json(
        &call(&client, "asset_import", animator(json!({"path": RIG}))).await,
        "asset_import",
    )["id"]
        .as_str()
        .map(|id| format!("asset:{id}"))
        .unwrap();

    // The mannequin, running the rig.
    let placed = call(
        &client,
        "prefab_instantiate",
        animator(json!({"asset": MANNEQUIN})),
    )
    .await;
    ok_json(&placed, "prefab_instantiate");
    let rows = call(
        &client,
        "query_run",
        animator(json!({"with": ["Skinned"], "select": ["Name"]})),
    )
    .await;
    let character = ok_json(&rows, "query_run")["rows"][0]["id"].clone();
    let set = call(
        &client,
        "component_set",
        animator(json!({"entity": character, "component": "RigInstance", "value": {"rig": rig}})),
    )
    .await;
    ok_json(&set, "component_set");
    ok_json(
        &call(&client, "scene_save", animator(json!({}))).await,
        "scene_save",
    );

    // Key a step: the foot lifts and moves forward over 24 frames.
    const CLIP: &str = "assets/anim/clips/step.clip.ron";
    let keys = json!([
        {"channel": "foot_ik.value.y", "frame": 0, "value": 0.08},
        {"channel": "foot_ik.value.y", "frame": 12, "value": 0.25},
        {"channel": "foot_ik.value.y", "frame": 24, "value": 0.08},
        {"channel": "foot_ik.value.z", "frame": 0, "value": 0.0},
        {"channel": "foot_ik.value.z", "frame": 24, "value": 0.3},
    ]);
    let keyed = call(
        &client,
        "anim_key_set",
        animator(json!({"path": CLIP, "rig": rig, "keys": keys, "looping": false})),
    )
    .await;
    let keyed = ok_json(&keyed, "anim_key_set");
    assert_eq!(
        (keyed["created"].clone(), keyed["frames"].clone()),
        (json!(true), json!(24)),
        "{keyed}"
    );
    let preview = call(
        &client,
        "anim_preview",
        animator(json!({"entity": character, "path": CLIP, "frame": 12})),
    )
    .await;
    assert_eq!(ok_json(&preview, "anim_preview")["posed"], true);
    let shot = json!({"width": 96, "height": 96, "view_mode": "normals",
        "rig": {"entities": [character], "show": ["controls", "chains"]},
        "view": {"eye": [2.0, 1.0, 2.0], "target": [0.0, 0.5, 0.0],
            "projection": {"Perspective": {"fov_y": 0.8, "near": 0.1, "far": 20.0}}}});
    let shot = call(&client, "capture_screenshot", animator(shot)).await;
    if shot.is_error == Some(true) {
        assert!(
            text(&shot).contains("GpuUnavailable"),
            "capture failed: {}",
            text(&shot)
        );
    }

    // Numbers, not pixels: the keyed frame's controls put the foot where they say.
    let sampled = call(
        &client,
        "anim_key_get",
        animator(json!({"path": CLIP, "frames": [12.0]})),
    )
    .await;
    let sampled = ok_json(&sampled, "anim_key_get");
    let value = |channel: &str| {
        sampled["channels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["channel"] == channel)
            .and_then(|c| c["samples"][0]["value"].as_f64())
            .unwrap_or_else(|| panic!("{channel}: {sampled}")) as f32
    };
    let target = [0.1, value("foot_ik.value.y"), value("foot_ik.value.z")];
    assert!((target[1] - 0.25).abs() < 1e-6, "{sampled}");
    let solved = call(
        &client,
        "rig_evaluate",
        animator(json!({"entity": character, "controls": {"foot_ik": {"Vec3": target}}})),
    )
    .await;
    let solved = ok_json(&solved, "rig_evaluate");
    let foot = evaluated_world(&solved, "foot_l");
    for k in 0..3 {
        assert!(
            (foot[k] - target[k]).abs() < 1e-3,
            "foot {foot:?} at {target:?}: {solved:#}"
        );
    }

    // Bake the step to bones (it plays with no rig), then undo the bake.
    const BAKED: &str = "assets/anim/clips/step_baked.clip.ron";
    let baked = call(
        &client,
        "rig_bake",
        animator(json!({"clip": CLIP, "to": "Bones", "path": BAKED})),
    )
    .await;
    let baked = ok_json(&baked, "rig_bake");
    assert!(baked["bones"].as_u64().is_some_and(|n| n >= 3), "{baked}");
    assert!(dir.path().join(BAKED).is_file());
    ok_json(
        &call(&client, "txn_undo", animator(json!({}))).await,
        "txn_undo",
    );
    assert!(
        !dir.path().join(BAKED).exists(),
        "undo removes the baked clip"
    );

    // Every edit is the animator's, in the journal.
    let actors: Vec<String> = history(&client)
        .await
        .iter()
        .filter_map(|e| e["actor"].as_str().map(str::to_owned))
        .collect();
    assert!(actors.iter().any(|a| a == "agent:animator#1"), "{actors:?}");

    // A pose library inside its paths is saved: the server checks `library`, not the pose name.
    const POSES: &str = "assets/anim/poses/legs.poselib.ron";
    let saved = call(
        &client,
        "rig_pose_save",
        animator(json!({"entity": character, "library": POSES, "pose": "lifted", "controls": ["foot_ik"]})),
    )
    .await;
    assert_eq!(ok_json(&saved, "rig_pose_save")["created"], true);
    assert!(dir.path().join(POSES).is_file());

    // The server holds the new writes to the animator's paths.
    let outside = [
        (
            "rig_apply",
            json!({"path": "scenes/legs.rig.ron", "skeleton": skin, "edits": mannequin_leg_ik()}),
            "scenes/legs.rig.ron",
        ),
        (
            "anim_key_set",
            json!({"path": "content/step.clip.ron", "rig": rig, "keys": [{"channel": "foot_ik.value.y", "frame": 0, "value": 0.1}]}),
            "content/step.clip.ron",
        ),
        (
            "anim_key_delete",
            json!({"path": "content/step.clip.ron", "from": 0, "to": 24}),
            "content/step.clip.ron",
        ),
        (
            "rig_bake",
            json!({"clip": CLIP, "to": "Bones", "path": "content/baked.clip.ron"}),
            "content/baked.clip.ron",
        ),
        (
            "rig_pose_save",
            json!({"entity": character, "library": "content/legs.poselib.ron", "pose": "lifted"}),
            "content/legs.poselib.ron",
        ),
        (
            "rig_pose_apply",
            json!({"clip": {"path": "content/step.clip.ron", "frame": 0}, "library": POSES, "pose": "lifted"}),
            "content/step.clip.ron",
        ),
    ];
    for (tool, args, path) in outside {
        let refused = call(&client, tool, animator(args)).await;
        assert!(
            text(&refused).contains("NotPermitted"),
            "{tool}: {}",
            text(&refused)
        );
        assert!(!dir.path().join(path).exists(), "{tool} wrote {path}");
    }
}

/// Plugin tools join no Studio role by default (decision D5): an unstamped mutating plugin call
/// is read-only-refused like any other, and a role's stamped call is refused by its tool scope
/// before the path check or the budget charge; read-only plugin calls run unstamped.
#[tokio::test]
async fn studio_gates_dynamic_plugin_tools_like_core_tools() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = studio_options(&dir, |t| t, |_| {});
    opts.modules
        .push(std::sync::Arc::new(crate::plugin_tools::TestPlug));
    let client = studio_client(opts).await;
    let enabled = call(&client, "testplug_enable", json!({})).await;
    assert_ne!(enabled.is_error, Some(true), "{}", text(&enabled));

    let unstamped = call(&client, "demo_rename", json!({})).await;
    assert_eq!(unstamped.is_error, Some(true));
    assert!(
        text(&unstamped).contains("read-only"),
        "{}",
        text(&unstamped)
    );

    let before = history(&client).await.len();
    let stamped = call(
        &client,
        "demo_rename",
        with(json!({}), "level-designer", "s/1"),
    )
    .await;
    assert_eq!(stamped.is_error, Some(true));
    assert!(
        text(&stamped).contains("role level-designer may not call demo_rename"),
        "{}",
        text(&stamped)
    );
    assert_eq!(history(&client).await.len(), before, "nothing ran");

    let greet = call(&client, "demo_greet", json!({"name": "Ada"})).await;
    assert_ne!(greet.is_error, Some(true), "{}", text(&greet));
    assert_eq!(greet.structured_content.unwrap()["greeting"], "hello, Ada");
}

/// Synced `plugin-*` roles (6.5b): `studio sync` wrote them to `policy.json` from the loaded
/// plugins; `concordia mcp` admits them only while that policy matches `studio/`, and takes no
/// other role from the file.
#[tokio::test]
async fn synced_plugin_roles_are_admitted_only_from_a_current_policy() {
    use concordia_studio::{POLICY_PATH, Roster, SyncOptions, ToolCatalog, sync};

    let dir = tempfile::tempdir().unwrap();
    let opts = studio_options(&dir, |t| t, |_| {});
    let first = studio_client(opts.clone()).await;
    let names: Vec<String> = first
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    let catalog = ToolCatalog::from_names(names);
    let roster = Roster::load(&dir.path().join("studio"), &catalog).unwrap();
    sync(
        dir.path(),
        Path::new("studio"),
        &roster,
        &catalog,
        SyncOptions::default(),
    )
    .unwrap();
    let path = dir.path().join(POLICY_PATH);
    let mut policy: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let role = json!({"tools": ["entity_spawn"], "write": [], "bash": null, "count": 1});
    policy["roles"]["plugin-acme-hello-greeter"] = role.clone();
    policy["roles"]["rogue"] = role;
    std::fs::write(&path, policy.to_string()).unwrap();

    let spawn = json!({"components": {"Name": "Wall"}});
    // A fresh server (its own policy cache) on the same engine and scene.
    let client = connect_with(opts.clone(), ClientConfig::default()).await;
    let greeter = call(
        &client,
        "entity_spawn",
        with(spawn.clone(), "plugin-acme-hello-greeter", "p/1"),
    )
    .await;
    assert_ne!(greeter.is_error, Some(true), "{}", text(&greeter));
    let rogue = call(&client, "entity_spawn", with(spawn.clone(), "rogue", "r/1")).await;
    assert_eq!(
        rogue.is_error,
        Some(true),
        "only plugin-* roles come from the file"
    );
    assert!(
        text(&rogue).contains("outside the Studio team"),
        "{}",
        text(&rogue)
    );

    policy["source_hash"] = json!("blake3:stale");
    std::fs::write(&path, policy.to_string()).unwrap();
    let client = connect_with(opts, ClientConfig::default()).await;
    let stale = call(
        &client,
        "entity_spawn",
        with(spawn, "plugin-acme-hello-greeter", "p/1"),
    )
    .await;
    assert_eq!(
        stale.is_error,
        Some(true),
        "a stale policy's plugin roles are ignored"
    );
    assert!(
        text(&stale).contains("outside the Studio team"),
        "{}",
        text(&stale)
    );
}

/// A synced `plugin-*` role never replaces a live role of the same name (here a project's own
/// role that happens to start with `plugin-`).
#[tokio::test]
async fn synced_plugin_roles_never_replace_live_roles() {
    use concordia_studio::{POLICY_PATH, Roster, SyncOptions, ToolCatalog, sync};

    let dir = tempfile::tempdir().unwrap();
    let local = |studio: &Path| {
        let writer = std::fs::read_to_string(studio.join("agents/writer.md")).unwrap();
        let role = writer
            .replace("role: writer", "role: plugin-local")
            .replace("color: yellow\n", "");
        std::fs::write(studio.join("agents/plugin-local.md"), role).unwrap();
    };
    let opts = studio_options(&dir, |t| t, local);
    let first = studio_client(opts.clone()).await;
    let names: Vec<String> = first
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    let catalog = ToolCatalog::from_names(names);
    let roster = Roster::load(&dir.path().join("studio"), &catalog).unwrap();
    sync(
        dir.path(),
        Path::new("studio"),
        &roster,
        &catalog,
        SyncOptions::default(),
    )
    .unwrap();
    let path = dir.path().join(POLICY_PATH);
    let mut policy: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(
        policy["roles"]["plugin-local"].is_object(),
        "synced: {policy}"
    );
    policy["roles"]["plugin-local"]["tools"] = json!(["entity_spawn"]);
    std::fs::write(&path, policy.to_string()).unwrap();

    let client = connect_with(opts, ClientConfig::default()).await;
    let spawn = json!({"components": {"Name": "Wall"}});
    let refused = call(&client, "entity_spawn", with(spawn, "plugin-local", "l/1")).await;
    assert_eq!(refused.is_error, Some(true), "the live role wins");
    assert!(
        text(&refused).contains("role plugin-local may not call entity_spawn"),
        "{}",
        text(&refused)
    );
}
