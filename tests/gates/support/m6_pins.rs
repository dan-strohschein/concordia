//! M6 gate item 7's pins: what an agent sees of a project without `[plugins]` (the MCP
//! `initialize` result, the core `tools/list`, the `schema_get` index) and every example scene's
//! canonical text, captured from a b92b5296 build (before M6) into
//! `tests/fixtures/m6/pre-m6-pins.json`. M6's deliberate changes are applied to the pins by name
//! ([`DELIBERATE`]); everything else must match exactly. The pins are never re-captured from
//! current code.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use concordia_tests::mcp_client::McpClient;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The commit the pins come from: origin/main before M6's first step.
pub(super) const PRE_M6: &str = "b92b5296";

/// The committed pins, repository-relative.
const FILE: &str = "tests/fixtures/m6/pre-m6-pins.json";

/// What a project without plugins shows an agent, and the example scenes' canonical text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Pins {
    /// The commit they were captured at.
    pub commit: String,
    /// The `initialize` result, its `serverInfo.version` blanked.
    pub initialize: Value,
    /// `tools/list`, in server order.
    pub tools: Vec<Value>,
    /// `schema_get` with no name.
    pub schema_index: Value,
    /// Each tracked example scene: `{blake3, bytes}` of `scene_text` after `scene_open`, or
    /// `{error}` with the error's kind.
    pub scenes: BTreeMap<String, Value>,
}

impl Pins {
    /// The committed pins.
    pub(super) fn read_committed() -> Self {
        let path = concordia_tests::repo_root().join(FILE);
        let text =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// Writes them as the committed pins.
    pub(super) fn write_committed(&self) {
        let path = concordia_tests::repo_root().join(FILE);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = serde_json::to_string_pretty(self).unwrap() + "\n";
        std::fs::write(&path, text).unwrap();
    }
}

/// One deliberate M6 change to what a project without plugins shows: what, which PR, and how
/// it rewrites the pre-M6 pins.
pub(super) struct Deliberate {
    /// What changed and why.
    pub what: &'static str,
    /// The PR that made it.
    pub pr: &'static str,
    /// Applies it to the pins (given the capture, for definitions a change adds as they are).
    pub apply: fn(&mut Pins, &Pins),
}

/// Deliberate changes since the pins (M6's, then later milestones'), in merge order.
pub(super) const DELIBERATE: &[Deliberate] = &[
    Deliberate {
        what: "the `plugin` actor kind: every actor `pattern` and its doc line gain `plugin`",
        pr: "#422 (6.2a)",
        apply: plugin_actor_kind,
    },
    Deliberate {
        what: "Close Scene and the project's name: methods and tools `project.info` and \
               `scene.close` (ADR-0382)",
        pr: "#450 (M18 18.11)",
        apply: close_scene_and_project_info,
    },
    Deliberate {
        what: "code tabs: methods `file.read` and `file.write` (ADR-0384; not agent tools)",
        pr: "#456 (M18 18.18)",
        apply: file_methods,
    },
    Deliberate {
        what: "the inactive state: core components `Hidden`, `Inactive` and the derived \
               `InactiveInHierarchy` (ADR-0442)",
        pr: "M21 21.6",
        apply: inactive_state,
    },
    Deliberate {
        what: "play-world add and remove: `component.add` and `component.remove` take `world` \
               (M21 21.6's open item)",
        pr: "M21 21.6 cleanup",
        apply: play_world_add_and_remove,
    },
    Deliberate {
        what: "struck-through text runs: every scene `TextRun` gains `strikethrough: false` \
               (dropped before hashing, `SCENE_FIELDS_ADDED`)",
        pr: "#526 (M21 21.21)",
        apply: scene_fields_added,
    },
    Deliberate {
        what: "text effects and cascade controls: every scene `TextRun` gains `effects: []` and \
               every `CascadeSettings` gains `distribution`, `transition` and `softness` at their \
               defaults (dropped before hashing, `SCENE_FIELDS_ADDED`)",
        pr: "M21 21.43, 21.44",
        apply: scene_fields_added,
    },
    Deliberate {
        what: "timers and scene connections: core components `Timer` (Godot's Timer) and \
               `SignalLinks` (Godot's `[connection]`s), with the `SignalLink` type",
        pr: "M21 21.25",
        apply: timers_and_signal_links,
    },
    Deliberate {
        what: "save games and user settings: core components `SaveCache` and `UserSettings` \
               (ADR-0445)",
        pr: "M21 21.26",
        apply: save_games,
    },
    Deliberate {
        what: "traces, character state and pause: `CharacterState`, `CharacterLaunch`, \
               `PauseMode` and the tick-when-paused markers, with their types",
        pr: "M21 21.27",
        apply: character_state_and_pause,
    },
    Deliberate {
        what: "input events: `InputListener`, `InputDevices`, `ScreenView` and their event and \
               rule types",
        pr: "M21 21.28",
        apply: input_events,
    },
    Deliberate {
        what: "run-time input-map edits: the `InputMapEdit` signal, its `InputMapOp` and `Any`; \
               `UserSettings` gains `input_mappings`",
        pr: "M21 21.33",
        apply: input_map_edits,
    },
    Deliberate {
        what: "the `player` actor kind: every actor `pattern` and its doc line gain `player`",
        pr: "M22 22.2b",
        apply: player_actor_kind,
    },
    Deliberate {
        what: "ownership: core component `OwnedBy` (despawned with its owner; hoisted bodies)",
        pr: "M21 21.45",
        apply: owned_by,
    },
    Deliberate {
        what: "ticks off and bus effects: the derived `TicksNever` marker, the `SetBusEffect` \
               signal and its `BusEffect`, `BusEffectDef` and `BusEffectSet` types (ADR-0483)",
        pr: "M21 21.48",
        apply: ticks_off_and_bus_effects,
    },
    Deliberate {
        what: "node metadata: core component `NodeMeta` (Godot's `set_meta`, Unreal's \
               instance-editable variables)",
        pr: "M21 21.50",
        apply: node_meta,
    },
    Deliberate {
        what: "widget transforms and colours, spin-box affixes and dropdown icons: every scene \
               `UiNode` gains `render`, `modulate` and `self_modulate`, every `UiSpinBox` \
               `prefix` and `suffix`, every `UiDropdown` `icons`, at their defaults (dropped \
               before hashing, `SCENE_FIELDS_ADDED` and `RENDER_AT_DEFAULT`)",
        pr: "M21 21.40, 21.58",
        apply: scene_fields_added,
    },
    Deliberate {
        what: "the M23 test room: a new example project with one scene",
        pr: "#696 (M23a 23a.7)",
        apply: test_room_scene,
    },
    Deliberate {
        what: "following: scene component `Follow` (a camera that keeps its offset from a target)",
        pr: "M22 22.3b",
        apply: follow,
    },
    Deliberate {
        what: "the M22 co-op sample: a new example project with one scene",
        pr: "M22 22.3e",
        apply: coop_scene,
    },
    Deliberate {
        what: "the M23 arena: a new example project with one scene",
        pr: "M23c",
        apply: arena_scene,
    },
    Deliberate {
        what: "slowest steps: `terra_stats` also lists the play schedule's slowest steps \
               (`slowest`, with its `StepTime`)",
        pr: "M7 7.7",
        apply: slowest_steps,
    },
    Deliberate {
        what: "the M7 crowd: a new example project with four scenes, and `MoveSpeed`",
        pr: "#733, #734 and the animated crowd (M7 7.7, 7.9)",
        apply: crowd_scenes,
    },
    Deliberate {
        what: "a lantern casts no shadow of itself: every local light in the two Lamplight town \
               scenes sets `near: 0.6` in its shadow settings (their new hashes are pinned)",
        pr: "M7 gate pictures",
        apply: lamplight_lantern_shadows,
    },
];

/// Field lines a deliberate change adds to every canonical scene, at their default; a scene's pin
/// hashes its text without them, so any other byte still has to match.
const SCENE_FIELDS_ADDED: &[&str] = &[
    "strikethrough: false,",
    "effects: [],",
    "distribution: None,",
    "transition: 0.0,",
    "softness: 1.0,",
    "modulate: (1.0, 1.0, 1.0, 1.0),",
    "self_modulate: (1.0, 1.0, 1.0, 1.0),",
    "prefix: \"\",",
    "suffix: \"\",",
    "icons: [],",
];

/// The inner lines of a `UiNode`'s `render: ( .. )` block at its defaults (M21 21.40).
const RENDER_AT_DEFAULT: &[&str] = &[
    "angle: 0.0,",
    "pivot: (0.5, 0.5),",
    "pivot_offset: (0.0, 0.0),",
    "scale: (1.0, 1.0),",
    "shear: (0.0, 0.0),",
    "translate: (0.0, 0.0),",
];

/// #526: the scene side is `SCENE_FIELDS_ADDED`, applied when a scene is captured.
fn scene_fields_added(_: &mut Pins, _: &Pins) {}

/// `text` without the lines of `SCENE_FIELDS_ADDED`.
fn without_added_fields(text: &str) -> String {
    let lines: Vec<&str> = text
        .split_inclusive('\n')
        .filter(|line| !SCENE_FIELDS_ADDED.contains(&line.trim()))
        .collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < lines.len() {
        match default_render_block(&lines[i..]) {
            Some(len) => i += len,
            None => {
                out.push_str(lines[i]);
                i += 1;
            }
        }
    }
    out
}

/// The length in lines of a `render: ( .. )` block at its defaults starting `lines`, if any.
fn default_render_block(lines: &[&str]) -> Option<usize> {
    if lines.first()?.trim() != "render: (" {
        return None;
    }
    let close = 1 + RENDER_AT_DEFAULT.len();
    let inner = lines.get(1..close)?;
    let all_default = inner
        .iter()
        .zip(RENDER_AT_DEFAULT)
        .all(|(line, default)| line.trim() == *default);
    (all_default && lines.get(close)?.trim() == "),").then_some(close + 1)
}

/// M21 21.50: `NodeMeta` joins the schema index (component and type).
fn node_meta(pins: &mut Pins, now: &Pins) {
    add_schema_entries(pins, now, &["NodeMeta"]);
}

/// M21 21.6 cleanup: two tools gain the optional `world` param and a sentence on it.
fn play_world_add_and_remove(pins: &mut Pins, now: &Pins) {
    replace_tools(pins, now, &["component_add", "component_remove"]);
}

/// M21 21.6: three core components join the schema index (components and types), by name.
fn inactive_state(pins: &mut Pins, _: &Pins) {
    let added = [
        (
            "Hidden",
            true,
            "Not drawn, with its subtree, but still simulated (Godot's `visible = false`).",
        ),
        (
            "Inactive",
            true,
            "Neither drawn nor simulated, with its subtree (Godot's disabled process mode).",
        ),
        (
            "InactiveInHierarchy",
            false,
            "Derived: the entity or an ancestor is `Inactive`; processors skip it. Never author it.",
        ),
    ];
    let schema = &mut pins.schema_index["schema"];
    for (name, addable, description) in added {
        let component = json!({"addable": addable, "category": "Core", "description": description, "name": name});
        let ty =
            json!({"category": "Core", "description": description, "kind": "struct", "name": name});
        for (list, entry) in [("components", component), ("types", ty)] {
            if let Some(items) = schema[list].as_array_mut() {
                let at = items.partition_point(|i| i["name"].as_str() < Some(name));
                items.insert(at, entry);
            }
        }
    }
}

/// M21 21.25: `Timer` and `SignalLinks` join the core components, and with `SignalLink` the
/// types, as they are now.
fn timers_and_signal_links(pins: &mut Pins, now: &Pins) {
    add_schema_entries(pins, now, &["SignalLink", "SignalLinks", "Timer"]);
}

/// M21 21.26: the save cache and user settings join the schema index.
fn save_games(pins: &mut Pins, now: &Pins) {
    add_schema_entries(pins, now, &["SaveCache", "UserSettings"]);
}

/// M21 21.27: character state, launches and the pause components join the schema index.
fn character_state_and_pause(pins: &mut Pins, now: &Pins) {
    add_schema_entries(
        pins,
        now,
        &[
            "CharacterLaunch",
            "CharacterState",
            "GroundState",
            "Mat4",
            "PauseMode",
            "PauseTick",
            "TicksOnlyWhenPaused",
            "TicksWhenPaused",
        ],
    );
}

/// M21 21.28: input listeners, devices and the screen view join the schema index.
fn input_events(pins: &mut Pins, now: &Pins) {
    add_schema_entries(
        pins,
        now,
        &[
            "ActionEvent",
            "ConsumeRule",
            "DeviceFilter",
            "EditKey",
            "GamepadAxis",
            "GamepadButton",
            "GamepadState",
            "InputButton",
            "InputDevices",
            "InputEvent",
            "InputListener",
            "InputMessage",
            "KeyCode",
            "ListenerStage",
            "MouseButton",
            "ScreenView",
            "TextInput",
            "TriggerEvent",
        ],
    );
}

/// M21 21.33: the input-map edit signal, its op and the `Any` JSON value its fields use join the
/// schema index (`UserSettings` is added as it is now, so its new field needs nothing here).
fn input_map_edits(pins: &mut Pins, now: &Pins) {
    add_schema_entries(pins, now, &["Any", "InputMapEdit", "InputMapOp"]);
}

/// M21 21.45: `OwnedBy` joins the core components, as it is now.
fn owned_by(pins: &mut Pins, now: &Pins) {
    add_schema_entries(pins, now, &["OwnedBy"]);
}

/// M23: the test room's scene, as it is now.
fn test_room_scene(pins: &mut Pins, now: &Pins) {
    new_scene(
        pins,
        now,
        "examples/m23-test-room/scenes/test_room.scene.ron",
    );
}

/// M22 22.3e: the co-op sample's scene, as it is now.
fn coop_scene(pins: &mut Pins, now: &Pins) {
    new_scene(pins, now, "examples/m22-coop/scenes/arena.scene.ron");
}

/// M23c: the arena's scene, as it is now.
fn arena_scene(pins: &mut Pins, now: &Pins) {
    new_scene(pins, now, "examples/m23-arena/scenes/arena.scene.ron");
}

/// M7 7.7: `terra_stats` gains `slowest`.
fn slowest_steps(pins: &mut Pins, now: &Pins) {
    replace_tools(pins, now, &["terra_stats"]);
}

/// M7: the crowd project's scenes; `MoveSpeed` joins the schema index.
fn crowd_scenes(pins: &mut Pins, now: &Pins) {
    new_scene(pins, now, "examples/m7-crowd/scenes/crowd.scene.ron");
    new_scene(pins, now, "examples/m7-crowd/scenes/crowd_10k.scene.ron");
    new_scene(pins, now, "examples/m7-crowd/scenes/square.scene.ron");
    new_scene(pins, now, "examples/m7-crowd/scenes/strollers.scene.ron");
    add_schema_entries(pins, now, &["MoveSpeed"]);
}

/// Pins a scene added since, as it is now; it must open.
fn new_scene(pins: &mut Pins, now: &Pins, scene: &str) {
    if let Some(pin) = now.scenes.get(scene) {
        assert!(pin["error"].is_null(), "{scene} doesn't open: {pin}");
        pins.scenes.insert(scene.to_owned(), pin.clone());
    }
}

/// M7: the two town scenes' lanterns cast no shadow of themselves.
fn lamplight_lantern_shadows(pins: &mut Pins, _: &Pins) {
    let scenes = [
        (
            "harbour_watch",
            "66592641cf8d193c0c8b68b1c7c431286435d38bfaf8cded5d5c806327c47647",
            1_004_196,
        ),
        (
            "town",
            "ef7b69729b4fb65b261d503d2bed08803daee0c90ce05330537977b44e01633f",
            1_002_181,
        ),
    ];
    for (name, hash, bytes) in scenes {
        let scene = format!("examples/m2-lamplight/scenes/{name}.scene.ron");
        if let Some(pin) = pins.scenes.get_mut(&scene) {
            pin["blake3"] = json!(hash);
            pin["bytes"] = json!(bytes);
        }
    }
}

/// M22 22.3b: `Follow` joins the schema index (component and type).
fn follow(pins: &mut Pins, now: &Pins) {
    add_schema_entries(pins, now, &["Follow"]);
}

/// M21 21.48: `TicksNever` and the bus-effect signal and types join the schema index, as they are
/// now (those the pinned project registers).
fn ticks_off_and_bus_effects(pins: &mut Pins, now: &Pins) {
    add_schema_entries(
        pins,
        now,
        &[
            "BusEffect",
            "BusEffectDef",
            "BusEffectSet",
            "SetBusEffect",
            "TicksNever",
        ],
    );
}

/// Adds the schema index's components and types a change named, as they are now, in name order
/// (every other entry stays pinned).
fn add_schema_entries(pins: &mut Pins, now: &Pins, names: &[&str]) {
    for list in ["components", "types"] {
        let Some(current) = now.schema_index["schema"][list].as_array() else {
            continue;
        };
        let Some(items) = pins.schema_index["schema"][list].as_array_mut() else {
            continue;
        };
        for entry in current {
            let name = entry["name"].as_str();
            if name.is_some_and(|n| names.contains(&n))
                && !items.iter().any(|i| i["name"].as_str() == name)
            {
                let at = items.partition_point(|i| i["name"].as_str() < name);
                items.insert(at, entry.clone());
            }
        }
    }
}

/// M18 18.11: two methods, both agent tools.
fn close_scene_and_project_info(pins: &mut Pins, now: &Pins) {
    add_methods(pins, &["project.info", "scene.close"]);
    add_tools(pins, now, &["project_info", "scene_close"]);
}

/// M18 18.18: two methods the editor's code tabs use; agents don't get them as tools.
fn file_methods(pins: &mut Pins, _: &Pins) {
    add_methods(pins, &["file.read", "file.write"]);
}

/// Adds method names to the schema index's sorted method list.
fn add_methods(pins: &mut Pins, names: &[&str]) {
    if let Some(methods) = pins.schema_index["schema"]["methods"].as_array_mut() {
        for name in names {
            let at = methods.partition_point(|m| m.as_str() < Some(*name));
            methods.insert(at, json!(name));
        }
    }
}

/// Adds tools a change made, with the definitions and server positions they have now (the
/// change named them; every other tool stays pinned).
fn add_tools(pins: &mut Pins, now: &Pins, names: &[&str]) {
    for (at, tool) in now.tools.iter().enumerate() {
        if names.contains(&tool["name"].as_str().unwrap_or_default()) {
            pins.tools.insert(at.min(pins.tools.len()), tool.clone());
        }
    }
}

/// Replaces pinned tools a change redefined with their definitions now (the change named them;
/// every other tool stays pinned).
fn replace_tools(pins: &mut Pins, now: &Pins, names: &[&str]) {
    let name = |t: &Value| t["name"].as_str().unwrap_or_default().to_owned();
    for tool in pins
        .tools
        .iter_mut()
        .filter(|t| names.contains(&name(t).as_str()))
    {
        if let Some(new) = now.tools.iter().find(|t| name(t) == name(tool)) {
            *tool = new.clone();
        }
    }
}

/// 6.2a: `ActorKind::Plugin` joins the actor grammar wherever a schema states it.
fn plugin_actor_kind(pins: &mut Pins, _: &Pins) {
    let swaps = [
        (
            "^(human|agent|system|tool|script):",
            "^(human|agent|system|tool|script|plugin):",
        ),
        (
            "<human|agent|system|tool|script>:",
            "<human|agent|system|tool|script|plugin>:",
        ),
    ];
    for value in pins
        .tools
        .iter_mut()
        .chain([&mut pins.schema_index, &mut pins.initialize])
    {
        for (old, new) in swaps {
            replace_in_strings(value, old, new);
        }
    }
}

/// M22 22.2b: `ActorKind::Player` joins the actor grammar wherever a schema states it.
fn player_actor_kind(pins: &mut Pins, _: &Pins) {
    let swaps = [
        (
            "^(human|agent|system|tool|script|plugin):",
            "^(human|agent|system|tool|script|plugin|player):",
        ),
        (
            "<human|agent|system|tool|script|plugin>:",
            "<human|agent|system|tool|script|plugin|player>:",
        ),
    ];
    for value in pins
        .tools
        .iter_mut()
        .chain([&mut pins.schema_index, &mut pins.initialize])
    {
        for (old, new) in swaps {
            replace_in_strings(value, old, new);
        }
    }
}

/// Replaces `old` with `new` in every string inside `value`.
fn replace_in_strings(value: &mut Value, old: &str, new: &str) {
    match value {
        Value::String(s) if s.contains(old) => *s = s.replace(old, new),
        Value::Array(items) => items
            .iter_mut()
            .for_each(|v| replace_in_strings(v, old, new)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|v| replace_in_strings(v, old, new)),
        _ => {}
    }
}

/// The pre-M6 pins with every deliberate change applied (`now` is the capture they're checked
/// against).
pub(super) fn apply_deliberate(mut pins: Pins, now: &Pins) -> Pins {
    for change in DELIBERATE {
        (change.apply)(&mut pins, now);
    }
    pins
}

/// Captures the pins from `bin` (a `concordia-mcp`), with the example projects under `root`.
pub(super) async fn capture(bin: &Path, root: &Path) -> Pins {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("pins");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("concordia.toml"),
        "[project]\nname = \"pins\"\n",
    )
    .unwrap();
    let client = spawn(bin, &project).await;
    let mut initialize = serde_json::to_value(client.server_info().expect("initialize")).unwrap();
    initialize["serverInfo"]["version"] = Value::Null;
    let tools = client
        .tools()
        .await
        .iter()
        .map(|t| serde_json::to_value(t).unwrap())
        .collect();
    let schema_index = call(&client, "schema_get", json!({}))
        .await
        .expect("schema_get");
    client.shutdown().await;
    Pins {
        commit: commit(root),
        initialize,
        tools,
        schema_index,
        scenes: scenes(bin, root, dir.path()).await,
    }
}

/// `root`'s commit, abbreviated as [`PRE_M6`] is.
fn commit(root: &Path) -> String {
    let out = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim()[..PRE_M6.len()].to_owned()
}

/// `bin` serving `project` with reproducible ids on one thread.
async fn spawn(bin: &Path, project: &Path) -> McpClient {
    let args = [
        "--project",
        project.to_str().unwrap(),
        "--actor",
        "agent:m6-pins",
        "--deterministic-ids",
        "6",
        "--threads",
        "1",
    ];
    McpClient::spawn(bin, &args)
        .await
        .unwrap_or_else(|e| panic!("{}: {e}", bin.display()))
}

/// A tool's result, or the error's kind.
async fn call(client: &McpClient, tool: &str, args: Value) -> Result<Value, String> {
    client.call(tool, args).await.map_err(|e| {
        let kind = e
            .data
            .as_ref()
            .map(|d| d["data"]["kind"].clone())
            .unwrap_or(Value::Null);
        kind.as_str().unwrap_or("unknown").to_owned()
    })
}

/// Every tracked example scene under `root`, opened in a copy of its project under `scratch`.
async fn scenes(bin: &Path, root: &Path, scratch: &Path) -> BTreeMap<String, Value> {
    let mut by_project: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for scene in tracked_scenes(root) {
        let project = project_of(root, &scene);
        let relative = Path::new(&scene).strip_prefix(&project).unwrap();
        by_project
            .entry(project)
            .or_default()
            .push(relative.to_str().unwrap().to_owned());
    }
    let mut pins = BTreeMap::new();
    for (project, scenes) in by_project {
        let copy = scratch.join(project.to_str().unwrap().replace('/', "_"));
        let skip = [".concordia", "build", "target"];
        concordia_tests::copy_project_skipping(&root.join(&project), &copy, &skip).unwrap();
        install_modules(&copy);
        let client = spawn(bin, &copy).await;
        for scene in scenes {
            let key = project.join(&scene).to_str().unwrap().to_owned();
            pins.insert(key, scene_pin(&client, &scene).await);
        }
        client.shutdown().await;
    }
    pins
}

/// Puts the project's built script modules (`[[scripts.module]]` paths under `build/`, which git
/// ignores) in place from the shared fixtures (`just wasm`, `just native-fixtures`), so its
/// scenes open with their module components registered.
fn install_modules(project: &Path) {
    let manifest = std::fs::read_to_string(project.join("concordia.toml")).unwrap();
    let manifest: toml::Table = toml::from_str(&manifest).unwrap();
    let modules = manifest
        .get("scripts")
        .and_then(|s| s.get("module"))
        .and_then(|m| m.as_array());
    for module in modules.into_iter().flatten() {
        let (Some(kind), Some(path)) = (module["kind"].as_str(), module["path"].as_str()) else {
            continue;
        };
        let Some(name) = path.strip_prefix("build/") else {
            continue;
        };
        let (built, file) = match kind {
            "wasm" => {
                let stem = name.trim_end_matches(".wasm");
                (concordia_tests::wasm_fixture_path(stem), name.to_owned())
            }
            "native" => {
                let file = format!("{name}.{}", std::env::consts::DLL_EXTENSION);
                (concordia_tests::native_fixture_path(name), file)
            }
            _ => continue,
        };
        let built = built.unwrap_or_else(|e| panic!("{}: {e}", project.display()));
        std::fs::create_dir_all(project.join("build")).unwrap();
        std::fs::copy(built, project.join("build").join(file)).unwrap();
    }
}

/// `scene`'s canonical text, hashed, or why it doesn't open.
async fn scene_pin(client: &McpClient, scene: &str) -> Value {
    if let Err(kind) = call(client, "scene_open", json!({"path": scene})).await {
        return json!({"error": kind});
    }
    match call(client, "scene_text", json!({})).await {
        Ok(out) => {
            let text = without_added_fields(out["text"].as_str().expect("scene text"));
            json!({"blake3": blake3::hash(text.as_bytes()).to_hex().to_string(), "bytes": text.len()})
        }
        Err(kind) => json!({"error": kind}),
    }
}

/// The tracked `examples/**/*.scene.ron` under `root`, sorted.
fn tracked_scenes(root: &Path) -> Vec<String> {
    let out = Command::new("git")
        .args(["ls-files", "examples/*.scene.ron"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success(), "git ls-files in {}", root.display());
    let mut scenes: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    scenes.sort();
    scenes
}

/// The nearest folder holding `concordia.toml` above `scene` (repository-relative).
fn project_of(root: &Path, scene: &str) -> PathBuf {
    let mut dir = Path::new(scene).parent();
    while let Some(d) = dir {
        if root.join(d).join("concordia.toml").is_file() {
            return d.to_owned();
        }
        dir = d.parent();
    }
    panic!("{scene} is in no project")
}

/// The most differences one part reports.
const MAX_DIFFS: usize = 40;

/// Asserts `now` equals `expected`, naming each difference (up to [`MAX_DIFFS`] a part).
pub(super) fn assert_same(expected: &Pins, now: &Pins) {
    let mut problems = Vec::new();
    diffs(
        "initialize",
        &expected.initialize,
        &now.initialize,
        &mut problems,
    );
    problems.extend(named_diffs("tools", &expected.tools, &now.tools));
    let mut schema = Vec::new();
    diffs(
        "schema_index",
        &expected.schema_index,
        &now.schema_index,
        &mut schema,
    );
    problems.extend(schema);
    let scenes = |p: &Pins| serde_json::to_value(&p.scenes).unwrap();
    let mut scene = Vec::new();
    diffs("scenes", &scenes(expected), &scenes(now), &mut scene);
    problems.extend(scene);
    let applied: Vec<String> = DELIBERATE
        .iter()
        .map(|d| format!("- {} ({})", d.what, d.pr))
        .collect();
    assert!(
        problems.is_empty(),
        "{} differences from the pre-M6 pins, after M6's deliberate changes:\n{}\n\n{}\n\nA \
         difference no PR made on purpose is a regression; never re-capture the pins to hide it.",
        problems.len(),
        applied.join("\n"),
        problems.join("\n")
    );
}

/// Entries of a list whose entries are all named: added, removed or changed, by name.
fn named_diffs(path: &str, expected: &[Value], now: &[Value]) -> Vec<String> {
    let by_name = |list: &[Value]| -> BTreeMap<String, Value> {
        let named = list
            .iter()
            .map(|t| (t["name"].as_str().unwrap().to_owned(), t.clone()));
        named.collect()
    };
    let (a, b) = (by_name(expected), by_name(now));
    let mut out = Vec::new();
    for name in a.keys().filter(|n| !b.contains_key(*n)) {
        out.push(format!("{path}: {name} is gone"));
    }
    for name in b.keys().filter(|n| !a.contains_key(*n)) {
        out.push(format!("{path}: {name} is new"));
    }
    for (name, entry) in &a {
        if let Some(now) = b.get(name) {
            diffs(&format!("{path}/{name}"), entry, now, &mut out);
        }
    }
    if out.is_empty() && expected != now {
        out.push(format!("{path}: the order or a repeated name changed"));
    }
    out
}

/// Whether every entry of `list` has a name.
fn all_named(list: &[Value]) -> bool {
    list.iter().all(|v| v["name"].is_string())
}

/// Each leaf where `a` and `b` differ, as `path: expected → now`, into `out` (at most
/// [`MAX_DIFFS`]).
fn diffs(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    if out.len() >= MAX_DIFFS || a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            let null = Value::Null;
            for k in keys {
                let (p, q) = (x.get(k).unwrap_or(&null), y.get(k).unwrap_or(&null));
                diffs(&format!("{path}/{k}"), p, q, out);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                diffs(&format!("{path}/{i}"), p, q, out);
            }
        }
        (Value::Array(x), Value::Array(y)) if all_named(x) && all_named(y) => {
            out.extend(named_diffs(path, x, y));
        }
        _ => out.push(format!("{path}: {} → {}", clip(a), clip(b))),
    }
}

/// `v` as JSON, cut to 300 characters.
fn clip(v: &Value) -> String {
    let text = v.to_string();
    match text.char_indices().nth(300) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text,
    }
}
