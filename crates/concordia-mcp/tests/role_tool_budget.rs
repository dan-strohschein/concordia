//! Per-role tool budgets (ADR-0073): each default role's generated tool definitions stay small.

use crate::common;

use std::collections::BTreeMap;
use std::path::Path;

use common::{connect_with, options};
use concordia_studio::{Roster, SyncOptions, ToolCatalog, sync};
use rmcp::model::ClientConfig;
use serde_json::Value;

/// The most tokens (4 chars each) one role's engine tool definitions may take (ADR-0073, raised
/// from 22k to 50k on 2026-11-21, to 55k on 2026-12-07 and to 100k on 2026-12-10, the author's
/// decision).
const ROLE_TOOL_BUDGET: usize = 100_000;

/// The roles the default team enables.
const ENABLED: [&str; 12] = [
    "animator",
    "composer",
    "director",
    "gameplay-programmer",
    "level-designer",
    "modeler",
    "qa-playtester",
    "sound-designer",
    "tech-artist",
    "ui-ux",
    "vfx-artist",
    "writer",
];

/// Every module a Studio project can enable, so every role's tools are served.
const MODULES: &str = "[input]\nmap = \"input/default.input.ron\"\n\n[physics]\n\n[nav]\n\n[assets]\n\n[anim]\n\n[rig]\n\n[audio]\n\n[ui]\n\n[render]\n\n[scripts]\n\n[replay]\n\n[gen]\n\n[fracture]\n\n[destruction]\n\n[cloth]\n\n[vfx]\n\n[net]\n\n[studio]\n";

/// The served tool definitions of a project with the default roster, by name.
async fn served_tools(dir: &tempfile::TempDir) -> BTreeMap<String, Value> {
    concordia_studio::init(dir.path(), Path::new("studio")).unwrap();
    std::fs::write(dir.path().join("concordia.toml"), MODULES).unwrap();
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
    let tools = client.list_all_tools().await.unwrap();
    tools
        .iter()
        .map(|t| (t.name.to_string(), serde_json::to_value(t).unwrap()))
        .collect()
}

/// Runs `studio sync` and returns each generated agent's engine tool names.
fn synced_role_tools(root: &Path, catalog: &ToolCatalog) -> BTreeMap<String, Vec<String>> {
    let roster = Roster::load(&root.join("studio"), catalog).unwrap();
    sync(
        root,
        Path::new("studio"),
        &roster,
        catalog,
        SyncOptions::default(),
    )
    .unwrap();
    std::fs::read_dir(root.join(".claude/agents"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|path| {
            let text = std::fs::read_to_string(&path).unwrap();
            let role = path.file_stem().unwrap().to_string_lossy().into_owned();
            (role, engine_tools(&text))
        })
        .collect()
}

/// The `mcp__concordia__*` names on an agent file's `tools:` line.
fn engine_tools(agent: &str) -> Vec<String> {
    let line = agent
        .lines()
        .find_map(|l| l.strip_prefix("tools: "))
        .unwrap_or_else(|| panic!("no tools line:\n{agent}"));
    line.split(", ")
        .filter_map(|t| t.trim().strip_prefix("mcp__concordia__"))
        .map(str::to_owned)
        .collect()
}

/// About how many tokens the named tools' definitions take.
fn tokens(tools: &[String], served: &BTreeMap<String, Value>) -> usize {
    tools
        .iter()
        .map(|name| {
            let def = served
                .get(name)
                .unwrap_or_else(|| panic!("{name} is not served"));
            serde_json::to_string(def).unwrap().len() / 4
        })
        .sum()
}

#[tokio::test]
async fn every_enabled_default_role_stays_under_its_tool_budget() {
    let dir = tempfile::tempdir().unwrap();
    let served = served_tools(&dir).await;
    let catalog = ToolCatalog::from_names(served.keys().cloned());
    let roles = synced_role_tools(dir.path(), &catalog);
    assert_eq!(
        roles.keys().map(String::as_str).collect::<Vec<_>>(),
        ENABLED
    );
    for (role, tools) in &roles {
        assert!(!tools.is_empty(), "{role} has engine tools");
    }
    let sizes: Vec<(String, usize, usize)> = roles
        .iter()
        .map(|(role, tools)| (role.clone(), tools.len(), tokens(tools, &served)))
        .collect();
    for (role, count, size) in &sizes {
        println!("{role}: {count} tools, about {size} tokens");
    }
    let over: Vec<String> = sizes
        .iter()
        .filter(|(_, _, size)| *size >= ROLE_TOOL_BUDGET)
        .map(|(role, count, size)| format!("{role}: {count} tools, about {size} tokens"))
        .collect();
    assert!(
        over.is_empty(),
        "over the {ROLE_TOOL_BUDGET}-token role budget: {over:?} (all roles: {sizes:?})"
    );
}

#[tokio::test]
async fn animator_is_enabled_with_anim_tools_under_budget() {
    let dir = tempfile::tempdir().unwrap();
    let served = served_tools(&dir).await;
    let catalog = ToolCatalog::from_names(served.keys().cloned());
    let roles = synced_role_tools(dir.path(), &catalog);
    let animator = roles.get("animator").expect("the animator is enabled");
    for tool in [
        "anim_inspect",
        "asset_import",
        "component_patch",
        "capture_screenshot",
        "sim_step",
        "scene_new",
        "rig_apply",
        "rig_bake",
        "anim_key_set",
        "anim_preview",
    ] {
        assert!(animator.iter().any(|t| t == tool), "{tool}: {animator:?}");
    }
    let size = tokens(animator, &served);
    println!("animator: {} tools, about {size} tokens", animator.len());
    assert!(
        size < ROLE_TOOL_BUDGET,
        "the animator's {} tools take about {size} tokens",
        animator.len()
    );
}

#[tokio::test]
async fn sound_designer_and_composer_are_enabled_with_audio_tools_under_budget() {
    let dir = tempfile::tempdir().unwrap();
    let served = served_tools(&dir).await;
    let catalog = ToolCatalog::from_names(served.keys().cloned());
    let roles = synced_role_tools(dir.path(), &catalog);
    for (role, needed) in [
        (
            "sound-designer",
            &[
                "audio_play",
                "audio_render",
                "audio_buses",
                "audio_inspect",
                "component_set",
                "asset_import",
            ][..],
        ),
        (
            "composer",
            &[
                "audio_play",
                "audio_render",
                "audio_buses",
                "component_set",
                "asset_import",
            ][..],
        ),
    ] {
        let tools = roles
            .get(role)
            .unwrap_or_else(|| panic!("{role} is enabled (A1)"));
        for tool in needed {
            assert!(tools.iter().any(|t| t == tool), "{role}: {tool}: {tools:?}");
        }
        let size = tokens(tools, &served);
        println!("{role}: {} tools, about {size} tokens", tools.len());
        assert!(
            size < ROLE_TOOL_BUDGET,
            "{role}'s {} tools take about {size} tokens",
            tools.len()
        );
    }
}

#[tokio::test]
async fn ui_ux_is_enabled_with_ui_tools_under_budget() {
    let dir = tempfile::tempdir().unwrap();
    let served = served_tools(&dir).await;
    let catalog = ToolCatalog::from_names(served.keys().cloned());
    let roles = synced_role_tools(dir.path(), &catalog);
    let tools = roles
        .get("ui-ux")
        .expect("the UI/UX designer is enabled (2.7b.1)");
    for tool in [
        "ui_inspect",
        "capture_screenshot",
        "entity_spawn",
        "component_set",
        "asset_import",
        "txn_begin",
    ] {
        assert!(tools.iter().any(|t| t == tool), "ui-ux: {tool}: {tools:?}");
    }
    let size = tokens(tools, &served);
    println!("ui-ux: {} tools, about {size} tokens", tools.len());
    assert!(
        size < ROLE_TOOL_BUDGET,
        "ui-ux's {} tools take about {size} tokens",
        tools.len()
    );
}

/// M8 8.10b: with `[fracture]`, `[destruction]` and `[cloth]`, the tech artist and the level
/// designer are served their fracture, destruction and garment tools, still under budget.
#[tokio::test]
async fn tech_artist_and_level_designer_get_the_m8_tools_under_budget() {
    let dir = tempfile::tempdir().unwrap();
    let served = served_tools(&dir).await;
    let catalog = ToolCatalog::from_names(served.keys().cloned());
    let roles = synced_role_tools(dir.path(), &catalog);
    for (role, needed) in [
        (
            "tech-artist",
            &[
                "fracture_generate",
                "fracture_inspect",
                "destruction_crumble",
                "destruction_apply_strain",
                "destruction_record",
                "destruction_play",
                "destruction_rebuild",
                "destruction_export",
                "cloth_create",
                "cloth_inspect",
                "cloth_set_map",
                "cloth_proxies",
                "cloth_vertices",
                "cloth_paint",
                "component_set",
            ][..],
        ),
        (
            "level-designer",
            &[
                "fracture_inspect",
                "destruction_crumble",
                "destruction_apply_strain",
                "destruction_record",
                "destruction_play",
            ][..],
        ),
    ] {
        let tools = roles
            .get(role)
            .unwrap_or_else(|| panic!("{role} is enabled"));
        for tool in needed {
            assert!(tools.iter().any(|t| t == tool), "{role}: {tool}: {tools:?}");
        }
        let size = tokens(tools, &served);
        println!("{role}: {} tools, about {size} tokens", tools.len());
        assert!(
            size < ROLE_TOOL_BUDGET,
            "{role}'s {} tools take about {size} tokens",
            tools.len()
        );
    }
}

/// M9 9.9b: the tech artist is served `render_set_gi` (tiers and GI's view modes), still under
/// budget.
#[tokio::test]
async fn tech_artist_gets_render_set_gi_under_budget() {
    let dir = tempfile::tempdir().unwrap();
    let served = served_tools(&dir).await;
    let catalog = ToolCatalog::from_names(served.keys().cloned());
    let roles = synced_role_tools(dir.path(), &catalog);
    let tools = roles
        .get("tech-artist")
        .expect("the tech artist is enabled");
    for tool in ["render_set_gi", "render_stats", "capture_screenshot"] {
        assert!(
            tools.iter().any(|t| t == tool),
            "tech-artist: {tool}: {tools:?}"
        );
    }
    let size = tokens(tools, &served);
    println!("tech-artist: {} tools, about {size} tokens", tools.len());
    assert!(
        size < ROLE_TOOL_BUDGET,
        "tech-artist's {} tools take about {size} tokens",
        tools.len()
    );
}

/// M16 16.7b: the tech artist reads, patches and undoes the camera's post settings with existing
/// tools (no new one, ADR-0073), still under budget.
#[tokio::test]
async fn tech_artist_gets_post_tuning_tools_under_budget() {
    let dir = tempfile::tempdir().unwrap();
    let served = served_tools(&dir).await;
    let catalog = ToolCatalog::from_names(served.keys().cloned());
    let roles = synced_role_tools(dir.path(), &catalog);
    let tools = roles
        .get("tech-artist")
        .expect("the tech artist is enabled");
    for tool in [
        "component_get",
        "component_patch",
        "txn_begin",
        "txn_commit",
        "txn_undo",
        "render_stats",
        "capture_screenshot",
    ] {
        assert!(
            tools.iter().any(|t| t == tool),
            "tech-artist: {tool}: {tools:?}"
        );
    }
    let size = tokens(tools, &served);
    println!("tech-artist: {} tools, about {size} tokens", tools.len());
    assert!(
        size < ROLE_TOOL_BUDGET,
        "tech-artist's {} tools take about {size} tokens",
        tools.len()
    );
}

/// M11 11.12: the VFX artist is enabled; every tool its role file names is served by name (3.3's
/// rule, against the real server with `[vfx]`), and its definitions stay under budget.
#[tokio::test]
async fn vfx_artist_scope_names_only_existing_tools() {
    let dir = tempfile::tempdir().unwrap();
    let served = served_tools(&dir).await;
    let role = concordia_studio::RoleFile::parse(
        &std::fs::read_to_string(dir.path().join("studio/agents/vfx-artist.md")).unwrap(),
    )
    .unwrap();
    for tool in &role.spec.mcp_tools {
        assert!(
            served.contains_key(tool),
            "vfx-artist names {tool}, which the server doesn't serve"
        );
    }
    let catalog = ToolCatalog::from_names(served.keys().cloned());
    let roles = synced_role_tools(dir.path(), &catalog);
    let tools = roles.get("vfx-artist").expect("the VFX artist is enabled");
    let mut named = role.spec.mcp_tools.clone();
    named.sort();
    let mut synced = tools.clone();
    synced.sort();
    assert_eq!(synced, named, "the generated agent has exactly its scope");
    let size = tokens(tools, &served);
    println!("vfx-artist: {} tools, about {size} tokens", tools.len());
    assert!(
        size < ROLE_TOOL_BUDGET,
        "vfx-artist's {} tools take about {size} tokens",
        tools.len()
    );
}

/// A test plugin shipping two Studio roles (`greeter`, `helper`) and the tool they use.
struct Roles;

const ROLES_ID: &str = "acme.roles";

impl concordia_evolve_api::Plugin for Roles {
    fn register(
        &self,
        r: &mut concordia_evolve_api::Registrar,
    ) -> Result<(), concordia_evolve_api::RegisterError> {
        let wave = concordia_evolve_api::MethodDesc::new("wave", "Wave at the player.");
        r.method(wave, |_, _| Ok(serde_json::json!("wave")))?;
        let role = |name: &str| {
            format!(
                "---\nrole: {name}\ndisplay_name: {name}\ndescription: A plugin role.\nmcp_tools: [roles_wave, entity_get]\n---\n# {name}\n"
            )
        };
        r.studio_role("greeter", &role("greeter"))?;
        r.studio_role("helper", &role("helper"))
    }
}

const ROLES_MANIFEST: &str = "[plugin]\nid = \"acme.roles\"\nversion = \"1.0.0\"\nconcordia = \"*\"\nevolve_api = \"^0.1\"\nlicense = \"MIT\"\ndescription = \"Roles.\"\n\n[[module]]\nkind = \"native\"\npath = \"build/roles\"\ntargets = [\"runtime\", \"editor\"]\n";

#[tokio::test]
async fn plugin_roles_sync_only_when_listed_and_stay_under_budget() {
    use std::sync::Arc;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    concordia_studio::init(root, Path::new("studio")).unwrap();
    let toml = format!(
        "{MODULES}\n[plugins]\n\"{ROLES_ID}\" = {{ path = \"plugins/roles\", enabled = true }}\n"
    );
    std::fs::write(root.join("concordia.toml"), toml).unwrap();
    std::fs::create_dir_all(root.join("input")).unwrap();
    let starter = concordia_input::InputMap::starter().to_ron().unwrap();
    std::fs::write(root.join("input/default.input.ron"), starter).unwrap();
    std::fs::create_dir_all(root.join("plugins/roles")).unwrap();
    std::fs::write(root.join("plugins/roles/evolve.toml"), ROLES_MANIFEST).unwrap();
    let team_path = root.join("studio/team.toml");
    let team = std::fs::read_to_string(&team_path).unwrap()
        + &format!("\n[plugins.\"{ROLES_ID}\"]\nroles = [\"greeter\"]\n");
    std::fs::write(&team_path, team).unwrap();

    // The app's modules, with the plugin linked into the native host.
    let mut modules = concordia_app::Project::load(root)
        .unwrap()
        .modules()
        .unwrap();
    assert_eq!(modules.last().map(|m| m.name()), Some("plugins"));
    modules.pop();
    let id = concordia_evolve::PluginId::new(ROLES_ID).unwrap();
    let host = concordia_evolve::NativeHost::new(root.join(".concordia/plugins/native"))
        .link(id, Box::new(Roles));
    modules.push(Arc::new(
        concordia_evolve::PluginsModule::new(root).with_host(Arc::new(host)),
    ));
    let mut opts = options(&dir);
    opts.modules = modules;
    opts.studio = Some("studio".into());
    opts.plugins = true;
    let client = connect_with(opts, ClientConfig::default()).await;
    let served: BTreeMap<String, Value> = client
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .map(|t| (t.name.to_string(), serde_json::to_value(t).unwrap()))
        .collect();
    assert!(
        served.contains_key("roles_wave"),
        "the plugin's tool is served"
    );

    // What `concordia studio sync` writes: the roster with the loaded plugins' offers.
    let roster = common::call(&client, "studio_roster", serde_json::json!({})).await;
    let roster = roster.structured_content.expect("structured");
    let role = |name: &str| {
        roster["roles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["role"] == name)
            .cloned()
    };
    let greeter = role("plugin-acme-roles-greeter").expect("the listed plugin role is offered");
    assert!(
        role("plugin-acme-roles-helper").is_none(),
        "a role team.toml doesn't list is not synced"
    );
    let tools: Vec<String> = serde_json::from_value(greeter["mcp_tools"].clone()).unwrap();
    assert_eq!(tools, ["entity_get", "roles_wave"], "{greeter}");
    let size = tokens(&tools, &served);
    assert!(
        size < ROLE_TOOL_BUDGET,
        "plugin role: about {size} tokens, over {ROLE_TOOL_BUDGET}"
    );
}
