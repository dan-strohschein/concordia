# ADR-0143: Plugin enable and disable lifecycle, the dynamic method tier and tools/list_changed
- Status: Accepted (M6 gate, 6.8, 2026-12-06; written as a 6.0 stub 2026-12-05, completed by 6.2b and 6.5b)
- Date: 2026-12-05
- Builds on: ADR-0011 (Evolve), ADR-0046 (engine modules), ADR-0073 (role tool budgets), ADR-0082 (shared engine)

## Context
Modules, methods and MCP tools are fixed at `Engine::new`: `MethodInfo` is made of `&'static` data and `fn` pointers, and MCP advertises no `listChanged`. The shared engine serves the editor and MCP together, so a restart costs every client (decision D7).

## Decision
- **Enable is live,** which deliberately differs from Unreal's restart. Types register dynamically, methods join an owned dynamic tier in `MethodRegistry`, MCP sends `notifications/tools/list_changed`, and systems join at the next `sim.play`.
- **Disable follows Unreal:** the tools go at once, components become opaque at the next `scene.open`, and disabling is refused during play.
- `concordia.toml` edits go through `Engine::write_text`, so they are undoable and attributed.
- Plugin tools never enter a default Studio role automatically. Plugin-shipped roles are enabled by the admin and checked against the 50k budget.
- **The dynamic method tier (6.2b):** `MethodRegistry` keeps its sorted `&'static` tier and gains an owned one beside it: `DynMethodInfo { name, owner, mutates, audience, description, params_schema, result_schema, invoke: Arc<dyn Fn(&mut Engine, &CallCtx, Value)> }`.
  - `register_dyn(owner, info)` validates the name (`domain.verb`) and the object schemas, then refuses with `NotPermitted` (−32016), naming both owners, any name or MCP tool name (`.` → `_`) a static or dynamic method already holds: a plugin can neither shadow a core method nor take another plugin's. `remove_owner(owner)` takes all of an owner's methods away at once (disable).
  - Dispatch looks in the static tier first, then the dynamic one, so a core method always wins. Actor resolution and the actor requirement for mutating methods are the same for both; a dynamic method receives its params as an object, without the already-resolved `actor`.
  - `MethodRegistry::all()` (an `AnyMethod` per method, static or dynamic, in name order), `lookup`, `all_names` and `generation` serve `schema.get` (the index lists dynamic methods; a dynamic method's description adds `owner`), method-not-found suggestions and MCP. The static accessors (`get`, `iter`, `names`) are unchanged, so with no dynamic method every output is byte-identical.
  - The tier lives behind the `Arc<MethodRegistry>` the engine already shares with its `EngineHandle`, so an in-process link sees registrations at once; it is an `RwLock`ed map, written only on the engine thread.
- **`tools/list_changed` (6.2b):** the change reaches MCP as a **registry generation** (a `tokio::sync::watch` counter `register_dyn` and `remove_owner` bump; `MethodRegistry::subscribe`), not an engine event: it needs no session, no event topic and no new method, and coalesces bursts. `concordia-mcp` relays it in two single-purpose steps: `lib.rs` follows the current connection's registry (re-subscribing after a reconnect, which itself counts as a change) into a server-level counter; `tools.rs` forwards that counter to each initialized client as `notifications/tools/list_changed` (rmcp's `notify_tool_list_changed`).
  - `tools.listChanged` is advertised, and the relay runs, **only when the project has a `[plugins]` section** (`Options::plugins`), so a project without plugins keeps a byte-identical `initialize` and `tools/list` (pinned by `core_tool_list_is_unchanged_without_plugins`).
  - `tools/list` and `tools/call` read the connected engine's registry, static plus dynamic, with the same `tool()` shaping and annotations; a dynamic tool's description is the plugin's text (no generated example, since there is no reflected type) and it declares its result schema as `outputSchema`.

- **The lifecycle (6.5b):** `concordia-evolve`'s `PluginsModule` is an engine module added (last, after every other module) only when `concordia.toml` has `[plugins]`; without it no method, tool, schema or scene changes.
  - **Hosts register by module kind** through the `PluginHost` trait (`load`, `reload`; unload is removing the owner's methods); 6.3's native host (dylibs and linked plugins) and 6.4's WASM host implement it. The engine works with a loaded plugin only through `LoadedPlugin` (its `PluginDesc`, method registration).
  - **Enabled plugins load when the engine starts** (`EngineModule::started`, a new hook called once after `Engine::new` built every registry); a plugin that fails is logged and shown by `plugin.list` with its error, never fatal.
  - **`concordia.toml` is the switch.** `plugin.enable` loads the plugin first (so a refused load writes nothing), then writes the entry with `Engine::write_text`, one undo step labelled `plugin.enable <id>` by the caller's actor; `plugin.disable` writes `enabled = false` the same way. Every edit, undo or redo of `concordia.toml` reaches `PluginsModule::documents_changed`, which reconciles the loaded set with the file: an undo of an enable disables, a redo enables again. Like every document edit, it needs an open scene (its command log holds the undo step).
  - **Disable** removes the plugin's methods (its tools go at once) and withdraws its Studio offer; its types stay registered (reflection can't unregister). Components already in the open edit world stay typed until the next `scene.open`, which reads them as opaque: the engine marks known plugins that aren't loaded as *inactive* (`Engine::set_inactive_plugins`, `ReadOptions::with_inactive`), so their components are opaque even though a type of that name is still registered. Disabling is refused (`NotPermitted`, −32016) while a play world exists, naming the play-world entities that hold the plugin's components (`data.entities`).
  - **`plugin.check`** adds 6.6a's project checks, the D5 tool-size warning (a method's tool definition, estimated at JSON length / 4, over 2k tokens) and the open scene's *missing plugins*: opaque components whose plugin isn't loaded, by plugin, with their component names and entity counts. It reports them itself rather than adding opaque names to `scene.info`, so no core schema changes.
  - **There is no `plugin.approve` or `plugin.grant`:** approval and grants stay human-only (ADR-0141).
- **Attached clients (6.5b):** the engine publishes a `methods` event (a new `events.subscribe` topic) whenever its method-registry generation moved during a call or a poll, carrying every plugin method's `schema.get` description. `RemoteEngine` subscribes on its watch connection, mirrors the host's plugin methods into its local registry at connect (from `schema.get`) and on every `methods` event, so an MCP server attached to the editor's engine lists the plugin tools and relays `tools/list_changed` exactly as a hosting one does. A mirrored method's local body is never run: calls go over the wire.

## Verified at the M6 gate (6.8)
- `m6_enable_live_over_mcp`: over a real `concordia-mcp`, `plugin_enable` loads each plugin and the client receives `notifications/tools/list_changed`; the new tools are listed and called, and `txn_history` attributes the plugins' edits to `plugin:<id>` and the agent's own to the agent.
- `m6_native_hot_reload`: `plugin_reload` during a simulation keeps the play world's values, notifies `tools/list_changed` for the new build's method, and the next tick runs the new system.
- `m6_disable_keeps_scene`: `plugin_disable` removes the tools at once (`tools/list_changed`) and the next `scene_open` keeps the components opaque.
- `m6_no_plugins_unchanged`: without `[plugins]`, `initialize` (no `listChanged`), the core `tools/list` and the schema index match pins captured before M6, except 6.2a's `plugin` actor kind.

## Consequences
- An agent can use a plugin's tools the moment it is enabled, and they disappear the moment it is disabled, without restarting the shared engine or the MCP server.
- Core names are safe: no plugin can replace or shadow a core or module method, even through the MCP tool-name mapping.
- An MCP server **attached** to an engine hosted by another process (the editor) mirrors that engine's plugin methods through the `methods` event (6.5b), so it lists their tools and sends `tools/list_changed` like a hosting server.
- Studio's tool catalog is built from the static tier, so plugin tools join no role by default (D5); plugin-shipped roles (6.5b) name them explicitly.
- Dynamic types still cannot be unregistered (by design); only methods are removed on disable.

## Alternatives considered
- Restart-to-apply for enabling too (Unreal): rejected, because it breaks the shared engine and the goal that an agent can use a plugin the moment it is enabled.
