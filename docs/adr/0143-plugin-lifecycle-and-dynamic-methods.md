# ADR-0143: Plugin enable and disable lifecycle, the dynamic method tier and tools/list_changed
- Status: Proposed (M6 6.0 stub, 2026-12-05; completed by 6.2b and 6.5b, accepted at the M6 gate)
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

## Consequences
- An agent can use a plugin's tools the moment it is enabled, and they disappear the moment it is disabled, without restarting the shared engine or the MCP server.
- Core names are safe: no plugin can replace or shadow a core or module method, even through the MCP tool-name mapping.
- An MCP server **attached** to an engine hosted by another process (the editor) builds its registry locally and does not yet see that engine's dynamic tier; 6.5b carries it over the wire (`schema.get` already lists dynamic methods) or the gate records it as a known gap. A server that hosts the engine, as the gate's does, sees it directly.
- Studio's tool catalog is built from the static tier, so plugin tools join no role by default (D5); plugin-shipped roles (6.5b) name them explicitly.
- Dynamic types still cannot be unregistered (by design); only methods are removed on disable.

## Alternatives considered
- Restart-to-apply for enabling too (Unreal): rejected, because it breaks the shared engine and the goal that an agent can use a plugin the moment it is enabled.
