//! M6's gate (Evolve, the plugin system; the plan's "Amended gate"). Every item drives the shipped
//! binaries as their users do: a human runs `concordia plugin …`, and an agent drives a real
//! `concordia-mcp` over stdio, with no API key (rule zero), on a temporary project holding copies
//! of the example plugins (`examples/plugins/hello-native` with `just native-fixtures`' library,
//! `examples/plugins/hello-wasm` with `just wasm`'s component). `just gate-tests M6` also runs,
//! by name, the crate tests that are gate items (its `m6)` arm).
//!
//! 1. `m6_add_approve_grant`: `plugin add` both, `approve` the native one, `grant` the WASM one;
//!    `evolve.lock` records the hashes, the grant and the approval.
//! 2. `m6_enable_live_over_mcp`: `plugin_enable` sends `tools/list_changed`; the plugins' tools
//!    are listed and called, and `txn_history` attributes their edits to `plugin:<id>`.
//! 3. `m6_denied_capability`: an ungranted capability is −32020 with the exact grant line.
//! 4. `m6_native_hot_reload`: the native library is swapped for its v2 build mid-simulation,
//!    approved, and `plugin_reload`ed; the next tick counts by two.
//! 5. `m6_disable_keeps_scene`: with both disabled the scene loads and saves byte for byte, and
//!    `plugin_check` lists the missing plugins and their components.
//! 6. `m6_replay_deterministic`: a session with both plugins' systems running records the same
//!    per-tick world hashes at 1 and 8 threads, and each recording replays on the other.
//! 7. `m6_no_plugins_unchanged`: without `[plugins]`, `initialize`, the core `tools/list`, the
//!    schema index and the example scenes match pins captured at b92b5296 (before M6), except
//!    for M6's deliberate changes, each applied to the pins by name.
//! 8. `m6_tampered_native_refused`: a changed approved native library or source is refused, with
//!    the approve line, until re-approved; so is a changed process module's script
//!    (`m6_tampered_process_module_refused`), and an `engine:first-party` approval forged onto
//!    another plugin is no approval (`m6_forged_first_party_approval_refused`).
//! 9. `m6_first_party_plugins`: `concordia new` enables `concordia.obj` and `concordia.sfx`,
//!    approved by the engine at their pinned hashes; importing an OBJ and generating a sound
//!    through them is byte for byte what the built-ins do with them off.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use concordia_evolve::{Lockfile, PluginId, content_hash, library_hash};
use concordia_tests::bins::{concordia_bin, concordia_mcp_bin};
use concordia_tests::mcp_client::{McpClient, ToolError};
use serde_json::{Value, json};

#[path = "support/m6_pins.rs"]
mod pins;

/// The example native plugin.
const NATIVE: &str = "concordia.hello-native";
/// The example WASM plugin.
const WASM: &str = "concordia.hello-wasm";
/// The native plugin's component.
const GREETER: &str = "concordia.hello-native.Greeter";
/// The WASM plugin's component.
const COUNTER: &str = "concordia.hello-wasm.Counter";
/// The native plugin's method, as an MCP tool.
const GREET: &str = "hello-native_greet";
/// The method only the native plugin's v2 build has.
const WAVE: &str = "hello-native_wave";
/// The WASM plugin's method, as an MCP tool.
const SPAWN_COUNTER: &str = "hello-wasm_spawn_counter";
/// The agent driving MCP.
const AGENT: &str = "agent:m6-gate";
/// The human running the CLI: `git config user.name` "Gate Human", slugged.
const HUMAN: &str = "human:gate-human";
/// The scene every item edits.
const SCENE: &str = "scenes/main.scene.ron";
/// How long a `tools/list_changed` may take.
const WAIT: Duration = Duration::from_secs(30);

/// A temporary project with copies of both example plugins and an isolated git identity.
struct Gate {
    dir: tempfile::TempDir,
}

impl Gate {
    /// A project named `m6-gate` (no `[plugins]` yet) with both plugins under `plugins/`.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let gate = Self { dir };
        let root = gate.root();
        std::fs::create_dir_all(&root).unwrap();
        write(&root, "concordia.toml", "[project]\nname = \"m6-gate\"\n");
        write(
            gate.dir.path(),
            "gitconfig",
            "[user]\n\tname = Gate Human\n",
        );
        let native = native_library("hello_native");
        copy_plugin("hello-native", &root, &native, &native_module());
        let wasm =
            concordia_tests::wasm_fixture_path("hello_wasm").unwrap_or_else(|e| panic!("{e}"));
        copy_plugin("hello-wasm", &root, &wasm, "build/hello_wasm.wasm");
        gate
    }

    /// The project root.
    fn root(&self) -> PathBuf {
        self.dir.path().join("game")
    }

    /// A plugin's folder in the project.
    fn plugin_dir(&self, id: &str) -> PathBuf {
        self.root()
            .join("plugins")
            .join(id.trim_start_matches("concordia."))
    }

    /// The native plugin's library in the project.
    fn native_library(&self) -> PathBuf {
        self.plugin_dir(NATIVE).join(native_module())
    }

    /// Runs `concordia plugin <args>` in the project as the gate's human, who confirms
    /// `approve`, `grant` and `revoke` through the test stand-in (review fix S2).
    fn cli(&self, args: &[&str]) -> Output {
        let mut command = Command::new(concordia_bin());
        command
            .arg("plugin")
            .args(args)
            .current_dir(self.root())
            .env("GIT_CONFIG_GLOBAL", self.dir.path().join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CEILING_DIRECTORIES", self.dir.path())
            .env("USER", "fallback");
        concordia_evolve::confirm_for_tests(&mut command, &self.root()).unwrap();
        command.output().expect("concordia runs")
    }

    /// [`Gate::cli`] that must succeed; its stdout.
    fn plugin(&self, args: &[&str]) -> String {
        let out = self.cli(args);
        assert!(
            out.status.success(),
            "concordia plugin {args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// Adds both plugins, approves the native one and grants the WASM one what it declares;
    /// then turns both off in `concordia.toml`, so the agent enables them live.
    fn trusted(&self) -> &Self {
        self.plugin(&["add", "plugins/hello-native"]);
        self.plugin(&["add", "plugins/hello-wasm"]);
        self.plugin(&["approve", NATIVE]);
        self.plugin(&["grant", WASM, "api.mutate"]);
        self.disable_in_toml();
        self
    }

    /// Marks every `[plugins]` entry `enabled = false`, as a human edits `concordia.toml`.
    fn disable_in_toml(&self) {
        disable_plugins_in_toml(&self.root());
    }

    /// The project's `evolve.lock`.
    fn lock(&self) -> Lockfile {
        let text = std::fs::read_to_string(self.root().join("evolve.lock")).unwrap();
        Lockfile::parse(&text).unwrap()
    }

    /// `concordia-mcp` on the project as the gate's agent, on `threads` job threads.
    async fn server(&self, threads: usize) -> McpClient {
        server(&self.root(), threads).await
    }
}

/// Marks every `[plugins]` entry (an inline table with a `path`) in `root`'s `concordia.toml`
/// `enabled = false`, as a human edits the file.
fn disable_plugins_in_toml(root: &Path) {
    let path = root.join("concordia.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut off = 0;
    let entry =
        |line: &str| line.starts_with('"') && line.contains("path = ") && line.ends_with(" }");
    let lines: Vec<String> = text
        .lines()
        .map(|line| match entry(line) && !line.contains("enabled") {
            true => {
                off += 1;
                format!("{}, enabled = false }}", &line[..line.len() - 2])
            }
            false => line.to_owned(),
        })
        .collect();
    assert!(off > 0, "no [plugins] entry to turn off: {text}");
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
}

/// `concordia-mcp --project root` as the gate's agent, with reproducible ids.
async fn server(root: &Path, threads: usize) -> McpClient {
    let threads = threads.to_string();
    let args = [
        "--project",
        root.to_str().expect("a UTF-8 project path"),
        "--actor",
        AGENT,
        "--deterministic-ids",
        "6",
        "--threads",
        &threads,
    ];
    McpClient::spawn(&concordia_mcp_bin(), &args)
        .await
        .expect("concordia-mcp starts")
}

/// Writes `relative` under `root`, creating its folders.
fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The native module's library path inside its plugin, as `evolve.toml`'s `build/hello_native`.
fn native_module() -> String {
    format!("build/hello_native.{}", std::env::consts::DLL_EXTENSION)
}

/// A built native fixture library (`just native-fixtures`).
fn native_library(name: &str) -> PathBuf {
    concordia_tests::native_fixture_path(name).unwrap_or_else(|e| panic!("{e}"))
}

/// Copies `examples/plugins/<name>` (without build output) into `root/plugins/<name>`, with the
/// built module `module` at `module_path`.
fn copy_plugin(name: &str, root: &Path, module: &Path, module_path: &str) {
    let from = concordia_tests::repo_root()
        .join("examples/plugins")
        .join(name);
    let to = root.join("plugins").join(name);
    concordia_tests::copy_project_skipping(&from, &to, &["target", "build"]).unwrap();
    let dst = to.join(module_path);
    std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
    std::fs::copy(module, dst).unwrap();
}

/// A tool call that must succeed.
async fn ok(client: &McpClient, tool: &str, args: Value) -> Value {
    client
        .call(tool, args.clone())
        .await
        .unwrap_or_else(|e| panic!("{tool} {args}: {}", e.text))
}

/// A tool call that must fail.
async fn fails(client: &McpClient, tool: &str, args: Value) -> ToolError {
    match client.call(tool, args.clone()).await {
        Ok(v) => panic!("{tool} {args} succeeded: {v}"),
        Err(e) => e,
    }
}

/// The served tool names.
async fn tool_names(client: &McpClient) -> Vec<String> {
    client
        .tools()
        .await
        .iter()
        .map(|t| t.name.to_string())
        .collect()
}

/// A new scene at [`SCENE`].
async fn new_scene(client: &McpClient) {
    ok(client, "scene_new", json!({"path": SCENE, "name": "Gate"})).await;
}

/// Opens [`SCENE`], creating it the first time.
async fn open_or_new(client: &McpClient, root: &Path) {
    match root.join(SCENE).is_file() {
        true => ok(client, "scene_open", json!({"path": SCENE})).await,
        false => ok(client, "scene_new", json!({"path": SCENE, "name": "Gate"})).await,
    };
}

/// `plugin_enable id`, which must notify `tools/list_changed` and list `tool`.
async fn enable(client: &McpClient, id: &str, tool: &str) {
    let seen = client.tools_changed_count();
    let out = ok(client, "plugin_enable", json!({"id": id})).await;
    assert_eq!(
        (out["enabled"].clone(), out["loaded"].clone()),
        (json!(true), json!(true)),
        "{out}"
    );
    client.tools_changed_after(seen, WAIT).await.unwrap();
    assert!(
        tool_names(client).await.contains(&tool.to_owned()),
        "{tool} listed after enabling {id}"
    );
}

/// `plugin_disable id`, which must notify `tools/list_changed` and drop `tool`.
async fn disable(client: &McpClient, id: &str, tool: &str) {
    let seen = client.tools_changed_count();
    ok(client, "plugin_disable", json!({"id": id})).await;
    client.tools_changed_after(seen, WAIT).await.unwrap();
    assert!(
        !tool_names(client).await.contains(&tool.to_owned()),
        "{tool} gone after disabling {id}"
    );
}

/// The structured error's `data`.
fn error_data(e: &ToolError) -> &Value {
    &e.data
        .as_ref()
        .unwrap_or_else(|| panic!("no structured error: {}", e.text))["data"]
}

/// A greeter spawned by the native plugin's method; its entity id.
async fn greet(client: &McpClient, name: &str) -> String {
    let out = ok(client, GREET, json!({"name": name})).await;
    out["entity"]
        .as_str()
        .unwrap_or_else(|| panic!("{out}"))
        .to_owned()
}

/// A counter spawned by the WASM plugin's method; its entity id.
async fn spawn_counter(client: &McpClient, start: u32) -> String {
    let out = ok(client, SPAWN_COUNTER, json!({"start": start})).await;
    out["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{out}"))
        .to_owned()
}

/// `entity`'s `component` field `field` in `world`.
async fn field(client: &McpClient, entity: &str, component: &str, field: &str, world: &str) -> u64 {
    let args = json!({"entity": entity, "component": component, "world": world});
    let out = ok(client, "component_get", args).await;
    out["value"][field]
        .as_u64()
        .unwrap_or_else(|| panic!("{out}"))
}

// Item 1 ------------------------------------------------------------------------------------------

/// Item 1: the CLI adds both plugins, approves the native one and grants the WASM one; the lock
/// records their content hashes, the native library's hash, the grant and who approved when.
#[test]
fn m6_add_approve_grant() {
    let gate = Gate::new();
    let added = gate.plugin(&["add", "plugins/hello-native"]);
    assert!(
        added.contains(&format!("concordia plugin approve {NATIVE}")),
        "add says what to do next: {added}"
    );
    gate.plugin(&["add", "plugins/hello-wasm"]);
    let before = gate.lock();
    let native_id = PluginId::new(NATIVE).unwrap();
    let wasm_id = PluginId::new(WASM).unwrap();
    assert!(
        before.get(&native_id).unwrap().approved.is_none(),
        "added, not approved"
    );
    assert_eq!(
        serde_json::to_value(&before.get(&wasm_id).unwrap().grants).unwrap(),
        json!({}),
        "nothing granted"
    );

    gate.plugin(&["approve", NATIVE]);
    gate.plugin(&["grant", WASM, "api.mutate"]);
    let lock = gate.lock();
    let native = lock.get(&native_id).expect("the native plugin is locked");
    let native_hash = content_hash(&gate.plugin_dir(NATIVE)).unwrap();
    assert_eq!(
        native.hash, native_hash,
        "the lock records the content hash"
    );
    let approval = native.approved.as_ref().expect("approved");
    assert_eq!(
        (&approval.hash, approval.by.as_str()),
        (&native_hash, HUMAN),
        "{approval:?}"
    );
    let library = library_hash(&gate.native_library()).unwrap();
    assert_eq!(
        approval.library_hash.as_ref(),
        Some(&library),
        "the approved library's own hash"
    );
    assert!(is_rfc3339_utc(&approval.at), "approved at {}", approval.at);

    let wasm = lock.get(&wasm_id).expect("the WASM plugin is locked");
    assert_eq!(wasm.hash, content_hash(&gate.plugin_dir(WASM)).unwrap());
    assert!(wasm.approved.is_none(), "WASM plugins need no approval");
    assert_eq!(
        serde_json::to_value(&wasm.grants).unwrap(),
        json!({"api": {"mutate": ["entity.*"]}}),
        "the declared api.mutate scope, and never net"
    );
    let toml = std::fs::read_to_string(gate.root().join("concordia.toml")).unwrap();
    for id in [NATIVE, WASM] {
        assert!(
            toml.contains(&format!("\"{id}\"")),
            "[plugins] lists {id}: {toml}"
        );
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ`.
fn is_rfc3339_utc(at: &str) -> bool {
    let shape = "dddd-dd-ddTdd:dd:ddZ";
    at.len() == shape.len()
        && at
            .chars()
            .zip(shape.chars())
            .all(|(c, s)| if s == 'd' { c.is_ascii_digit() } else { c == s })
}

// Item 2 ------------------------------------------------------------------------------------------

/// Item 2: enabling each plugin over MCP notifies `tools/list_changed` and lists its tools; the
/// agent spawns with both plugins' components and calls both plugins' methods, and the journal
/// attributes the plugins' own edits to `plugin:<id>` and the agent's to the agent.
#[tokio::test]
async fn m6_enable_live_over_mcp() {
    let gate = Gate::new();
    gate.trusted();
    let client = gate.server(1).await;
    let info = client.server_info().expect("initialize result");
    let tools = info
        .capabilities
        .tools
        .clone()
        .expect("the tools capability");
    assert_eq!(tools.list_changed, Some(true), "listChanged with [plugins]");
    new_scene(&client).await;
    let names = tool_names(&client).await;
    assert!(!names.contains(&GREET.to_owned()) && !names.contains(&SPAWN_COUNTER.to_owned()));

    enable(&client, NATIVE, GREET).await;
    enable(&client, WASM, SPAWN_COUNTER).await;
    let greeter = greet(&client, "Ada").await;
    let counter = spawn_counter(&client, 5).await;
    let components =
        json!({"Name": "Both", GREETER: {"greeting": "hi", "count": 0}, COUNTER: {"count": 1}});
    let own = ok(&client, "entity_spawn", json!({"components": components})).await;
    let own = own["id"].as_str().unwrap().to_owned();
    assert_eq!(field(&client, &greeter, GREETER, "count", "edit").await, 0);
    assert_eq!(field(&client, &counter, COUNTER, "count", "edit").await, 5);
    assert_eq!(field(&client, &own, COUNTER, "count", "edit").await, 1);

    let history = ok(&client, "txn_history", json!({"limit": 100})).await;
    let actor_of = |entity: &str| -> Vec<String> {
        let entries = history["entries"].as_array().unwrap();
        let touched = entries.iter().filter(|e| e["kind"] == "commit");
        let touched = touched.filter(|e| {
            e["entities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|id| id == entity)
        });
        touched
            .map(|e| e["actor"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        actor_of(&greeter),
        [format!("plugin:{NATIVE}")],
        "{history}"
    );
    assert_eq!(actor_of(&counter), [format!("plugin:{WASM}")], "{history}");
    assert_eq!(actor_of(&own), [AGENT], "{history}");
    client.shutdown().await;
}

// Item 3 ------------------------------------------------------------------------------------------

/// Item 3: the WASM plugin, enabled without its grant, is refused −32020 when it spawns, and the
/// first suggestion is the exact `concordia plugin grant` line, which then works.
#[tokio::test]
async fn m6_denied_capability() {
    let gate = Gate::new();
    gate.plugin(&["add", "plugins/hello-wasm"]);
    gate.disable_in_toml();
    let client = gate.server(1).await;
    new_scene(&client).await;
    enable(&client, WASM, SPAWN_COUNTER).await;

    let denied = fails(&client, SPAWN_COUNTER, json!({"start": 1})).await;
    let error = denied.data.as_ref().unwrap();
    assert_eq!(error["code"], -32020, "{error}");
    let data = error_data(&denied);
    assert_eq!(data["kind"], "CapabilityDenied", "{data}");
    let line = format!("concordia plugin grant {WASM} api.mutate=entity.spawn");
    assert_eq!(data["suggestions"][0], json!(line), "{data}");
    assert!(
        denied.text.contains(&line),
        "the agent reads the line: {}",
        denied.text
    );
    client.shutdown().await;

    let args: Vec<&str> = line.split(' ').skip(2).collect();
    gate.plugin(&args);
    let client = gate.server(1).await;
    open_or_new(&client, &gate.root()).await;
    spawn_counter(&client, 1).await;
    client.shutdown().await;
}

// Item 4 ------------------------------------------------------------------------------------------

/// Item 4: mid-simulation, the native library is replaced by its v2 build, approved by the human
/// and `plugin_reload`ed; the next tick counts by two instead of one, and v2's method is listed.
#[tokio::test]
async fn m6_native_hot_reload() {
    let gate = Gate::new();
    gate.trusted();
    let client = gate.server(1).await;
    new_scene(&client).await;
    enable(&client, NATIVE, GREET).await;
    let greeter = greet(&client, "Ada").await;
    ok(&client, "sim_step", json!({"ticks": 3})).await;
    assert_eq!(
        field(&client, &greeter, GREETER, "count", "play").await,
        3,
        "v1 adds one a tick"
    );

    std::fs::copy(native_library("hello_native_v2"), gate.native_library()).unwrap();
    let refused = fails(&client, "plugin_reload", json!({"id": NATIVE})).await;
    assert!(
        refused
            .text
            .contains(&format!("concordia plugin approve {NATIVE}")),
        "{}",
        refused.text
    );
    gate.plugin(&["approve", NATIVE]);
    let seen = client.tools_changed_count();
    ok(&client, "plugin_reload", json!({"id": NATIVE})).await;
    client.tools_changed_after(seen, WAIT).await.unwrap();
    assert!(
        tool_names(&client).await.contains(&WAVE.to_owned()),
        "v2's method"
    );
    assert_eq!(
        field(&client, &greeter, GREETER, "count", "play").await,
        3,
        "the value migrated"
    );
    ok(&client, "sim_step", json!({"ticks": 1})).await;
    assert_eq!(
        field(&client, &greeter, GREETER, "count", "play").await,
        5,
        "v2 adds two"
    );
    ok(&client, "sim_stop", json!({})).await;
    client.shutdown().await;
}

// Item 5 ------------------------------------------------------------------------------------------

/// Item 5: a scene with both plugins' components, saved; with both plugins disabled it opens,
/// saves byte for byte, and `plugin_check` names both missing plugins and their components.
#[tokio::test]
async fn m6_disable_keeps_scene() {
    let gate = Gate::new();
    gate.trusted();
    let client = gate.server(1).await;
    new_scene(&client).await;
    enable(&client, NATIVE, GREET).await;
    enable(&client, WASM, SPAWN_COUNTER).await;
    let ada = greet(&client, "Ada").await;
    greet(&client, "Grace").await;
    let counter = spawn_counter(&client, 7).await;
    ok(&client, "scene_save", json!({})).await;
    let saved = std::fs::read(gate.root().join(SCENE)).unwrap();
    let text = String::from_utf8_lossy(&saved);
    assert!(text.contains(GREETER) && text.contains(COUNTER), "{text}");

    disable(&client, NATIVE, GREET).await;
    disable(&client, WASM, SPAWN_COUNTER).await;
    // Disabling edits `concordia.toml` in the scene's log (6.5b), so the scene is dirty; saving
    // it changes no byte.
    ok(&client, "scene_save", json!({})).await;
    let resaved = std::fs::read(gate.root().join(SCENE)).unwrap();
    assert!(saved == resaved, "saving after disabling changes no byte");
    ok(&client, "scene_open", json!({"path": SCENE})).await;
    // Edits in the opaque state, with both plugins' types still registered (review C1).
    let copies = ok(&client, "entity_duplicate", json!({"ids": [ada, counter]})).await;
    for (copy, component) in copies["ids"]
        .as_array()
        .unwrap()
        .iter()
        .zip([GREETER, COUNTER])
    {
        let args = json!({"entity": copy, "component": component});
        let out = ok(&client, "component_get", args).await;
        assert_eq!(out["value"]["opaque"], true, "copied opaque: {out}");
    }
    ok(&client, "entity_despawn", json!({"id": ada})).await;
    ok(&client, "txn_undo", json!({})).await;
    ok(&client, "txn_undo", json!({})).await;
    ok(
        &client,
        "scene_save",
        json!({"path": "scenes/again.scene.ron"}),
    )
    .await;
    let again = std::fs::read(gate.root().join("scenes/again.scene.ron")).unwrap();
    assert!(
        saved == again,
        "saved byte for byte:\n{}",
        String::from_utf8_lossy(&again)
    );

    let check = ok(&client, "plugin_check", json!({})).await;
    let missing = check["missing"]
        .as_array()
        .unwrap_or_else(|| panic!("{check}"));
    let found: Vec<(Value, Value, Value)> = missing
        .iter()
        .map(|m| {
            (
                m["plugin"].clone(),
                m["components"].clone(),
                m["entities"].clone(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (json!(NATIVE), json!([GREETER]), json!(2)),
            (json!(WASM), json!([COUNTER]), json!(1)),
        ],
        "{check}"
    );

    // Re-enabling makes the values typed again at once (review C2); the final save keeps them.
    enable(&client, NATIVE, GREET).await;
    enable(&client, WASM, SPAWN_COUNTER).await;
    let args = json!({"entity": ada, "component": GREETER});
    let typed = ok(&client, "component_get", args).await;
    assert!(typed["value"].get("opaque").is_none(), "typed: {typed}");
    ok(&client, "scene_save", json!({"path": SCENE})).await;
    let final_save = std::fs::read(gate.root().join(SCENE)).unwrap();
    assert!(saved == final_save, "re-enabled, saved byte for byte");
    disable(&client, NATIVE, GREET).await;
    disable(&client, WASM, SPAWN_COUNTER).await;
    ok(&client, "scene_save", json!({})).await;
    client.shutdown().await;

    // A fresh server on the project (both still disabled) opens the scene too.
    let client = gate.server(1).await;
    ok(&client, "scene_open", json!({"path": SCENE})).await;
    let out = ok(&client, "scene_text", json!({})).await;
    assert_eq!(
        out["text"].as_str().map(str::as_bytes),
        Some(saved.as_slice()),
        "{out}"
    );
    client.shutdown().await;
}

// Item 6 ------------------------------------------------------------------------------------------

/// Ticks each recording runs.
const REPLAY_TICKS: u64 = 240;

/// A project with both plugins enabled and a saved scene holding their components; the id of
/// the entity with both.
async fn replay_project() -> (Gate, String) {
    let gate = Gate::new();
    let manifest = gate.root().join("concordia.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, text + "\n[replay]\n").unwrap();
    gate.trusted();
    let client = gate.server(1).await;
    new_scene(&client).await;
    enable(&client, NATIVE, GREET).await;
    enable(&client, WASM, SPAWN_COUNTER).await;
    for (i, name) in ["Ada", "Grace", "Barbara", "Frances"]
        .into_iter()
        .enumerate()
    {
        greet(&client, name).await;
        spawn_counter(&client, u32::try_from(i).unwrap() * 10).await;
    }
    let both =
        json!({"Name": "Both", GREETER: {"greeting": "hi", "count": 0}, COUNTER: {"count": 0}});
    let both = ok(&client, "entity_spawn", json!({"components": both})).await;
    ok(&client, "scene_save", json!({})).await;
    client.shutdown().await;
    (gate, both["id"].as_str().unwrap().to_owned())
}

/// Records [`REPLAY_TICKS`] ticks of the scene at `threads` threads into `path`; the replay.
async fn record(root: &Path, threads: usize, path: &str) -> concordia_replay::Replay {
    let client = server(root, threads).await;
    ok(&client, "scene_open", json!({"path": SCENE})).await;
    ok(
        &client,
        "replay_record",
        json!({"action": "start", "path": path}),
    )
    .await;
    ok(&client, "sim_step", json!({"ticks": REPLAY_TICKS})).await;
    ok(&client, "replay_record", json!({"action": "stop"})).await;
    client.shutdown().await;
    let text = std::fs::read_to_string(root.join(path)).unwrap();
    concordia_replay::read_replay(&text).unwrap()
}

/// Replays `path` at `threads` threads: it must verify with no divergence; the final hash.
async fn verify(root: &Path, threads: usize, path: &str) -> Value {
    let client = server(root, threads).await;
    ok(&client, "scene_open", json!({"path": SCENE})).await;
    let run = ok(&client, "replay_run", json!({"path": path})).await;
    client.shutdown().await;
    assert_eq!(
        (&run["ok"], &run["divergence"], &run["ticks"]),
        (&json!(true), &Value::Null, &json!(REPLAY_TICKS)),
        "{path} at {threads} threads: {run}"
    );
    run["world_hash"].clone()
}

/// The first tick whose world hash differs between `a` and `b`, with both hashes.
fn first_difference(
    a: &concordia_replay::Replay,
    b: &concordia_replay::Replay,
) -> Option<(u64, String, String)> {
    (1..=a.ticks.max(b.ticks)).find_map(|tick| {
        let (x, y) = (a.tick_hash(tick), b.tick_hash(tick));
        (x != y).then(|| {
            (
                tick,
                x.unwrap_or("-").to_owned(),
                y.unwrap_or("-").to_owned(),
            )
        })
    })
}

/// Item 6 (the determinism check deferred from 6.4 and 6.5b): a session with both plugins'
/// systems running records identical per-tick world hashes at 1 and 8 threads, each recording
/// replays with no divergence at the other thread count, and the plugins' systems really ran.
#[tokio::test]
async fn m6_replay_deterministic() {
    let (gate, both) = replay_project().await;
    let root = gate.root();
    let one = record(&root, 1, "tests/replays/one.replay.ron").await;
    let eight = record(&root, 8, "tests/replays/eight.replay.ron").await;
    assert_eq!(one.ticks, REPLAY_TICKS);
    assert!(!one.hashes.is_empty(), "per-tick hashes recorded");
    assert_eq!(
        first_difference(&one, &eight),
        None,
        "first differing tick (1 thread, 8 threads)"
    );
    assert_eq!(one.checkpoints, eight.checkpoints);
    assert_ne!(
        one.tick_hash(1),
        one.tick_hash(2),
        "the plugins' systems change the world every tick"
    );

    let a = verify(&root, 8, "tests/replays/one.replay.ron").await;
    let b = verify(&root, 1, "tests/replays/eight.replay.ron").await;
    assert_eq!(a, b, "the same final world");

    // The systems ran: after the session, each greeter counted every tick, each counter moved.
    let client = gate.server(8).await;
    ok(&client, "scene_open", json!({"path": SCENE})).await;
    ok(&client, "sim_step", json!({"ticks": 2})).await;
    assert_eq!(
        field(&client, &both, GREETER, "count", "play").await,
        2,
        "the native system ran"
    );
    assert!(
        field(&client, &both, COUNTER, "count", "play").await >= 2,
        "the WASM system ran"
    );
    client.shutdown().await;
}

// Item 7 ------------------------------------------------------------------------------------------

/// Item 7: without `[plugins]`, `initialize`, the core `tools/list`, the schema index and every
/// example scene match the pins captured at b92b5296, after applying M6's deliberate changes
/// ([`pins::DELIBERATE`]) to the pins.
#[tokio::test]
async fn m6_no_plugins_unchanged() {
    let pinned = pins::Pins::read_committed();
    assert_eq!(pinned.commit, pins::PRE_M6, "pins come from before M6");
    let now = pins::capture(&concordia_mcp_bin(), &concordia_tests::repo_root()).await;
    let expected = pins::apply_deliberate(pinned, &now);
    pins::assert_same(&expected, &now);
}

/// Captures the pins from a build of b92b5296 (never from current code): check b92b5296 out into
/// a scratch worktree, build its `concordia-mcp`, then run this test with
/// `CONCORDIA_M6_PIN_BIN=<its target/debug/concordia-mcp>` and `CONCORDIA_M6_PIN_ROOT=<its
/// root>`. It writes `tests/fixtures/m6/pre-m6-pins.json`.
#[tokio::test]
#[ignore = "captures the pre-M6 pins from a b92b5296 build; run by hand"]
async fn m6_capture_pre_m6_pins() {
    let var =
        |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name}")));
    let bin = var("CONCORDIA_M6_PIN_BIN");
    let root = var("CONCORDIA_M6_PIN_ROOT");
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()
        .unwrap();
    let head = String::from_utf8(head.stdout).unwrap();
    assert!(
        head.starts_with(pins::PRE_M6),
        "{} is at {head}, not {}",
        root.display(),
        pins::PRE_M6
    );
    let captured = pins::capture(&bin, &root).await;
    captured.write_committed();
}

// Item 8 ------------------------------------------------------------------------------------------

/// Item 8: an added line in the approved native library, or in its plugin's source, is refused
/// with the approve line until the human approves again; then it loads.
#[tokio::test]
async fn m6_tampered_native_refused() {
    let gate = Gate::new();
    gate.trusted();
    let approve = format!("concordia plugin approve {NATIVE}");
    let library = gate.native_library();
    let source = gate.plugin_dir(NATIVE).join("src/lib.rs");
    for tampered in [&library, &source] {
        let mut bytes = std::fs::read(tampered).unwrap();
        bytes.extend_from_slice(b"\n// tampered\n");
        std::fs::write(tampered, &bytes).unwrap();

        let client = gate.server(1).await;
        open_or_new(&client, &gate.root()).await;
        let refused = fails(&client, "plugin_enable", json!({"id": NATIVE})).await;
        let suggestions = error_data(&refused)["suggestions"].to_string();
        assert!(
            suggestions.contains(&approve),
            "{}: {}",
            tampered.display(),
            refused.text
        );
        assert!(
            !tool_names(&client).await.contains(&GREET.to_owned()),
            "not loaded"
        );
        client.shutdown().await;

        gate.plugin(&["approve", NATIVE]);
        let client = gate.server(1).await;
        open_or_new(&client, &gate.root()).await;
        enable(&client, NATIVE, GREET).await;
        greet(&client, "Ada").await;
        disable(&client, NATIVE, GREET).await;
        client.shutdown().await;
    }
}

// Item 8, process modules and forged approvals -----------------------------------------------------------------------

/// 6.7b's echo process plugin (a gen provider run by `python3`).
const ECHO: &str = "acme.echo";

/// The echo plugin's `evolve.toml` (6.7b's `sfx_plugin` test plugin).
const ECHO_MANIFEST: &str = r#"[plugin]
id = "acme.echo"
version = "2.1.0"
concordia = "*"
evolve_api = "^0.1"
license = "MIT"
description = "Echoes its request's text into a file."

[[module]]
kind = "process"
path = "bin/echo_plugin.py"
targets = ["tool", "editor"]
launcher = ["python3", "-I"]
gen = { id = "echo", kind = "texture", extensions = ["ron"] }
"#;

/// A material the echo writes (the file must import).
const ECHO_MATERIAL: &str =
    "(\n    base_color: (0.78, 0.76, 0.72, 1.0),\n    metallic: 0.0,\n    roughness: 0.9,\n)\n";

/// Item 8, process modules (6.7b): an approved process plugin whose script gains a line is
/// refused with the approve line until re-approved, then serves `gen_run`.
#[tokio::test]
async fn m6_tampered_process_module_refused() {
    let gate = Gate::new();
    let root = gate.root();
    let toml = std::fs::read_to_string(root.join("concordia.toml")).unwrap();
    write(
        &root,
        "concordia.toml",
        &format!("{toml}\n[assets]\n\n[gen]\n"),
    );
    write(&root, "plugins/echo/evolve.toml", ECHO_MANIFEST);
    let script = concordia_tests::repo_root()
        .join("crates/concordia-gen/tests/fixtures/plugin/echo_plugin.py");
    let script_text = std::fs::read_to_string(script).unwrap();
    write(&root, "plugins/echo/bin/echo_plugin.py", &script_text);
    gate.plugin(&["add", "plugins/echo"]);
    gate.plugin(&["approve", ECHO]);
    gate.disable_in_toml();
    write(
        &root,
        "plugins/echo/bin/echo_plugin.py",
        &format!("{script_text}\n# tampered\n"),
    );

    let approve = format!("concordia plugin approve {ECHO}");
    let client = gate.server(1).await;
    open_or_new(&client, &root).await;
    let refused = fails(&client, "plugin_enable", json!({"id": ECHO})).await;
    let suggestions = error_data(&refused)["suggestions"].to_string();
    assert!(suggestions.contains(&approve), "{}", refused.text);
    client.shutdown().await;

    gate.plugin(&["approve", ECHO]);
    let client = gate.server(1).await;
    open_or_new(&client, &root).await;
    ok(&client, "plugin_enable", json!({"id": ECHO})).await;
    let run = json!({"provider": "echo", "request": {"text": ECHO_MATERIAL}, "seed": 9, "path": "assets/echo.material.ron"});
    ok(&client, "gen_run", run).await;
    let written = std::fs::read_to_string(root.join("assets/echo.material.ron")).unwrap();
    assert_eq!(written, ECHO_MATERIAL);
    client.shutdown().await;
}

/// Item 8, forged approvals (6.7a): `engine:first-party` written by hand on a plugin that isn't
/// in the engine's catalogue is no approval; the human's approval then loads it.
#[tokio::test]
async fn m6_forged_first_party_approval_refused() {
    let gate = Gate::new();
    let root = gate.root();
    gate.plugin(&["add", "plugins/hello-native"]);
    gate.disable_in_toml();
    let hash = content_hash(&gate.plugin_dir(NATIVE)).unwrap();
    let lock_path = root.join("evolve.lock");
    let text = std::fs::read_to_string(&lock_path).unwrap();
    let by = concordia_evolve::FIRST_PARTY_APPROVER;
    let forged = format!(
        "{text}approved = {{ hash = \"{hash}\", by = \"{by}\", at = \"2026-12-06T12:00:00Z\" }}\n"
    );
    std::fs::write(&lock_path, &forged).unwrap();
    let parsed = Lockfile::parse(&forged).expect("the forged lock parses");
    let entry = parsed.get(&PluginId::new(NATIVE).unwrap()).unwrap();
    assert_eq!(
        entry.approved.as_ref().map(|a| a.by.as_str()),
        Some(by),
        "forged"
    );

    let client = gate.server(1).await;
    open_or_new(&client, &root).await;
    let refused = fails(&client, "plugin_enable", json!({"id": NATIVE})).await;
    let suggestions = error_data(&refused)["suggestions"].to_string();
    assert!(
        suggestions.contains(&format!("concordia plugin approve {NATIVE}")),
        "{}",
        refused.text
    );
    let check = ok(&client, "plugin_check", json!({"id": NATIVE})).await;
    assert_eq!(check["ok"], false, "{check}");
    client.shutdown().await;

    gate.plugin(&["approve", NATIVE]);
    let client = gate.server(1).await;
    open_or_new(&client, &root).await;
    enable(&client, NATIVE, GREET).await;
    client.shutdown().await;
}

// Item 9 ------------------------------------------------------------------------------------------

/// The engine's first-party plugins.
const FIRST_PARTY: [&str; 2] = ["concordia.obj", "concordia.sfx"];

/// `concordia new <dir> --no-studio` (the gate drives the engine directly, as M3's replay gate
/// does); `dir`.
fn new_game(dir: &Path) -> PathBuf {
    let out = Command::new(concordia_bin())
        .arg("new")
        .arg(dir)
        .arg("--no-studio")
        .output()
        .expect("concordia new runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    dir.to_path_buf()
}

/// The OBJ and the generated sound, project-relative.
const MADE: [&str; 2] = ["assets/models/rock.obj", "assets/sfx/boom.wav"];

/// Copies `from`'s sidecars of [`MADE`] to `to`, so both import under the same asset ids (the
/// asset database's ids are random; an existing sidecar keeps its id), as 6.7a's test does.
fn copy_sidecars(from: &Path, to: &Path) {
    for rel in MADE {
        let target = concordia_assets::Sidecar::path_for(&to.join(rel));
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::copy(concordia_assets::Sidecar::path_for(&from.join(rel)), target).unwrap();
    }
}

/// What an OBJ import and an Sfx `gen_run` leave in a new project: the import result, the
/// sidecars' bytes, every DDC file's BLAKE3 and the WAV's bytes.
async fn import_and_generate(
    root: &Path,
) -> (Value, Vec<u8>, Vec<u8>, Vec<(String, String)>, Vec<u8>) {
    let obj = concordia_unwrap::corpus::generate_obj("obj_rock").unwrap();
    write(root, MADE[0], &obj);
    let client = server(root, 1).await;
    ok(
        &client,
        "scene_open",
        json!({"path": "scenes/main.scene.ron"}),
    )
    .await;
    let imported = ok(&client, "asset_import", json!({"path": MADE[0]})).await;
    let sfx =
        json!({"provider": "sfx", "request": {"preset": "explosion"}, "seed": 3, "path": MADE[1]});
    ok(&client, "gen_run", sfx).await;
    client.shutdown().await;
    let sidecar = |rel: &str| {
        let path = concordia_assets::Sidecar::path_for(&root.join(rel));
        std::fs::read(path).unwrap()
    };
    let wav = std::fs::read(root.join(MADE[1])).unwrap();
    (
        imported,
        sidecar(MADE[0]),
        sidecar(MADE[1]),
        ddc_files(root),
        wav,
    )
}

/// Every file under `.concordia/ddc`, project-relative, with its BLAKE3, sorted.
fn ddc_files(root: &Path) -> Vec<(String, String)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                let hash = blake3::hash(&std::fs::read(&path).unwrap())
                    .to_hex()
                    .to_string();
                out.push((rel, hash));
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join(".concordia/ddc"), root, &mut out);
    out.sort();
    out
}

/// Item 9: a `concordia new` project enables `concordia.obj` and `concordia.sfx` at their pinned
/// hashes, approved by `engine:first-party`; it imports an OBJ and generates a sound through
/// them, byte for byte what the built-ins make with the plugins off.
#[tokio::test]
async fn m6_first_party_plugins() {
    let dir = tempfile::tempdir().unwrap();
    let plugged = new_game(&dir.path().join("plugged"));
    let pinned = concordia_app::first_party().unwrap();
    let text = std::fs::read_to_string(plugged.join("evolve.lock")).unwrap();
    let lock = Lockfile::parse(&text).unwrap();
    for id in FIRST_PARTY {
        let id = PluginId::new(id).unwrap();
        let entry = lock
            .get(&id)
            .unwrap_or_else(|| panic!("{id} locked: {text}"));
        assert_eq!(
            Some(&entry.hash),
            pinned.pinned(&id),
            "{id}: the pinned hash"
        );
        let approval = entry.approved.as_ref().expect("approved");
        assert_eq!(approval.by, concordia_evolve::FIRST_PARTY_APPROVER, "{id}");
    }

    let client = server(&plugged, 1).await;
    ok(
        &client,
        "scene_open",
        json!({"path": "scenes/main.scene.ron"}),
    )
    .await;
    let listed = ok(&client, "plugin_list", json!({})).await;
    client.shutdown().await;
    for id in FIRST_PARTY {
        let row = listed["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id);
        let row = row.unwrap_or_else(|| panic!("{id} listed: {listed}"));
        assert_eq!(
            (&row["enabled"], &row["loaded"]),
            (&json!(true), &json!(true)),
            "{row}"
        );
    }
    let row = |id: &str| {
        listed["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(
        row("concordia.obj")["importers"],
        json!(["obj"]),
        "{listed}"
    );
    assert_eq!(
        row("concordia.sfx")["gen_providers"],
        json!(["sfx"]),
        "{listed}"
    );

    let built_in = new_game(&dir.path().join("built-in"));
    disable_plugins_in_toml(&built_in);
    let through_plugins = import_and_generate(&plugged).await;
    copy_sidecars(&plugged, &built_in);
    let through_built_ins = import_and_generate(&built_in).await;
    assert_eq!(through_plugins.0, through_built_ins.0, "the import result");
    assert!(
        through_plugins.1 == through_built_ins.1,
        "the OBJ sidecar's bytes"
    );
    assert!(
        through_plugins.2 == through_built_ins.2,
        "the WAV sidecar's bytes"
    );
    assert_eq!(through_plugins.3, through_built_ins.3, "the derived data");
    assert!(through_plugins.4 == through_built_ins.4, "the WAV's bytes");
    assert_eq!(
        blake3::hash(&through_plugins.4).to_hex().to_string(),
        "e58b2f67ae2f2cc8f2f2c0591489abc2c5b08050ad3680d82b77f48496b5b9c8",
        "6.7b's pre-M6 pin of explosion at seed 3"
    );
}
