# M6: Evolve (plugin system)
Status: Refined (6.0 approved 2026-12-05); wave 0 starting · Depends on: M0 (reflection, command log, Engine API, MCP), M2 (tier-1 native hot-reload host `concordia-script-native`, WASM component host `concordia-script-wasm`, importer framework); can run in parallel with M3 · Detail level: **Refined (6.0)** · Estimated effort: ~7 weeks (range 5–10; was ~10), author plus agents

> **From M5's refinement (2026-12-03):** M5's importers keep unmapped source components out of scenes, in an `import-provenance.ron` sidecar (ADR-0122), and leave unknown-component preservation in scenes to M6. They are built on today's `Importer` trait and methods, so M6's `Registrar::importer` can wrap them without changing their tests. A GDExtension on the reference port's path is stubbed in Rust by M5; native plugins are M6's.

> Outline plan. Phases, tests-first lists and the gate are set; APIs and file layouts are refined when M2's two script hosts exist, because Evolve reuses them rather than building new loaders (no duplicate functionality).

## Refinement (phase 6.0, approved by the author 2026-12-05)
This section wins over the outline text below wherever they differ. The full draft, with file and line references, was checked against origin/main b92b5296.

### Facts from the code that change the outline
1. **The native ABI** (`concordia-script-abi`, `ModuleV1 {describe, run, free}`) passes only bytes and JSON descriptors, and types register as dynamic reflected types.
   - A dylib cannot hand over `Registrar::component::<T>()`. `concordia-evolve-api` builds descriptors and a dispatch table on the guest side, as `export_module!` does.
   - Shipping builds use the existing `ModuleSource::Linked` static path.
   - Copy-on-load, reload with migration and rollback, guest-side `catch_unwind` and the mutable-statics check are reused.
2. **The WASM host** (`concordia:game@0.1.0`, wasmtime =51.0.1) has fuel, NaN canonicalisation, closed WASI and no per-module capability gating at all. Evolve adds a per-plugin policy and a `concordia:evolve` WIT package.
3. **Modules, methods and MCP tools are fixed at `Engine::new`.** `MethodInfo` is `&'static` plus `fn` pointers, and MCP advertises no `listChanged`, although rmcp 3.11 supports it. Plugins need a dynamic method tier and `tools/list_changed`.
4. **There are no named schedule sets,** only Terra `Phase` with after/before, and systems can't be removed. Plugin systems take a Phase plus namespaced ordering and join at the next `sim.play`.
5. **The scene reader rejects unknown components.** It has no byte spans and no schema hash anywhere. Reflection can't unregister types (dynamic types leak by design).
6. **`concordia.toml` denies unknown sections,** so `[plugins]` is explicit. `ActorKind` has no `plugin`; adding it touches 8 snapshots and the editor TS types. The highest error code is −32019.
7. **`concordia-gen` already has out-of-process `[[gen.plugin]]`.** The render graph has no outside hook. The editor has no panel registry, and M18 is rewriting the shell now.

### Overlaps
- **M2 hosts:** reused. `ModuleV2` = V1 plus `call`, and V1 still loads. There is no second loader.
- **M5 importers and ADR-0122:** `Registrar::importer` wraps `Importer` unchanged, and provenance is untouched.
- **M3 gen:** wraps `ContentProvider`. `[[gen.plugin]]` becomes the legacy spelling of an Evolve `kind="process"` module (one runner).
- **M3s Studio and ADR-0073:** plugin roles and skills sync as `plugin-<id>-<role>`, enabled only in `team.toml` and budget-checked.
- **M1/M18 panels and the M4 render graph:** deferred.
- **M17 and M14:** no overlap.
- **The backlog's LLM WIT idea:** becomes an Evolve point later.

### Decisions (approved by the author 2026-12-05)
- **D1 Extension points.**
  - In M6: components and resources, systems, Engine API methods (become MCP tools), importers, gen providers, Studio roles and skills.
  - Deferred: **editor panels**, until after M18 (no registry, and M18 owns those files today; a later design would use an iframe with a postMessage capability bridge), and **render passes** (no public hook).
  - Both names are reserved in the manifest and refused with an actionable error, plus a backlog row.
- **D2 WASM capabilities.**
  - Default: nothing granted.
  - Named and scoped grants: `fs.read`/`fs.write` (project-relative preopens), `api.read`, `api.mutate` (method globs, run as `plugin:<id>`), `assets.import`.
  - `net` is declared but never grantable in M6.
  - A denial is −32020 `CapabilityDenied`, with the exact `concordia plugin grant …` line in `suggestions`.
  - Fuel stops runaway plugins. The granularity is measured by spike S1.
- **D3 Native trust.**
  - A plugin loads only with a human approval of its exact BLAKE3 content hash: `concordia plugin approve`, CLI only, refused over MCP.
  - A hash change means it is not loaded until re-approved.
  - `evolve.lock` records id, version, source (path or git plus a full revision), hash, `evolve_api`, the resolved dependencies, modules, grants, and `approved {hash, by, at}`.
  - Unreal has no approval step; that is a by-design difference (ADR-0141).
- **D4 Dogfood.**
  - Importer: **OBJ**, as `concordia.obj`.
  - Gen provider: **Sfx**, as `concordia.sfx`.
  - Both are native and statically linked, so pinned hashes can't move. `concordia new` enables them.
  - The WASM gen path is covered by `hello-wasm`.
- **D5 Tools and the budget.**
  - Plugin methods are `<id-last-segment>.<verb>`, and a cross-plugin duplicate is an error naming both.
  - They are live in `tools/list` via `list_changed`.
  - They never enter a default role automatically; plugin-shipped roles are admin-enabled and checked against the 50k budget.
  - `plugin check` warns on any tool definition over 2k tokens.
- **D6 Unknown components.**
  - Plugin components are always namespaced `"<plugin-id>.<Type>"`, matching Unreal's module paths.
  - An unknown name whose prefix is a known plugin id becomes an opaque component, kept and re-emitted byte for byte. Any other unknown name is still an error with did-you-mean.
  - Opaque components are read-only (`component.set` names the missing plugin).
  - **Scene format impact: none** (no version bump). Spike S2 decides between a generic re-emit and span slicing.
- **D7 Lifecycle.**
  - **Enable is live, a deliberate difference from Unreal's restart:** dynamic types, the method tier, `tools/list_changed`, and systems at the next play.
  - **Disable follows Unreal:** tools go at once; components become opaque at the next `scene.open`; it is refused during play.
  - `concordia.toml` is edited through `Engine::write_text`, so it is undoable and attributed.

### Spikes (wave 0; their numbers go to the author before the decision)
- **S1: WIT shape and capability granularity** (about half a day).
  - Shapes: A, one world with SDK defaults; B, a core world plus `include` worlds.
  - Measures, each on `hello-wasm`: guest lines, `.wasm` size, instantiate plus describe time (median of 50), host lines, the missing-export error. Also the gated-call overhead (median of 10⁵ calls), boolean against glob.
  - Rule: choose B if guest code ≤ 1.2× A and instantiation ≤ 1.5× A; choose scoped grants if they cost ≤ 1 µs more per call.
- **S2: the opaque round trip** (about half a day).
  - Every repo scene and prefab, with all components opaque: re-emit, and count byte-identical files. Then the same with span slicing.
  - Rule: the generic re-emit if it is 100% identical; otherwise span slicing, with its parse cost reported.

### Steps and waves (one PR each, TDD, at most 4 implementers, branches `m6/6.x-<slug>`)
- **W0:** S1 and S2 in parallel with:
  - **6.1** `concordia-evolve`: manifest, `[plugins]`, resolution, lockfile, licence. Pure, no loading.
  - **6.2a** the `plugin:<id>` actor and −32020.
- **W1:**
  - **6.2b** `concordia-evolve-api`, the dynamic method tier and MCP `listChanged` (ADR-0140, 0143).
  - **6.5a** opaque components (ADR-0142).
  - **6.6a** CLI `plugin new|add|remove|list|check|approve|grant`.
- **W2:**
  - **6.3** native host: `ModuleV2`, the approval gate, hot reload, static link, `hello-native`.
  - **6.4** WASM host: the `concordia:evolve` world, the capability policy, `hello-wasm` (ADR-0141, 0144).
  - **6.5b** engine integration: `PluginsModule`; `plugin.list|enable|disable|reload|check`; the importer, gen and Studio hooks; determinism at 1 and 8 threads.
- **W3:**
  - **6.6b** templates, `build|package`, and the Studio skill "write a plugin".
  - **6.7a** OBJ as a plugin.
  - **6.7b** Sfx plus the `process` kind.
  - The lead drafts the close-out docs.
- **W4:** **6.8** gate and docs.

### Amended gate (`just gate-tests M6`, over MCP, no API key)
1. `add` and approve hello-native; grant hello-wasm. The lock records the hashes, grants and approval.
2. After `plugin_enable` comes `tools/list_changed`. The agent spawns with plugin components and calls a plugin method, and the journal shows `plugin:<id>`.
3. A denied WASM capability returns −32020 with the grant line.
4. A native system is hot-reloaded mid-simulation and the change is visible at the next tick.
5. Disable both: the scene loads, saves byte-identically, and `plugin_check` lists the missing plugins.
6. A replay with plugins is bit-identical at 1 and 8 threads.
7. With no plugins, the core `tools/list`, the example scenes and the schema index match pins taken before M6.
8. A tampered native plugin is refused until re-approved.
9. OBJ and Sfx run as plugins with their pinned hashes.
- `gate-live M6` is defined; the author runs it, not the team.

### ADR stubs (block 0140–0159; registry checked: no 014x files, row reserves 0140–0142)
0140 extension-point versioning · 0141 trust, capabilities and lockfile · 0142 opaque components · 0143 enable/disable lifecycle, dynamic method tier and `tools/list_changed` · 0144 the `concordia:evolve` WIT world. All are Proposed stubs in the plans PR, completed by their steps, and Accepted at the gate.

### Engines
- **Matched with Unreal:** a descriptor per plugin (`.uplugin` becomes `evolve.toml`), module target types, per-project enablement, plugin dependencies, disable on reload.
- **By design:** live enable, semver ranges, approval and capabilities, WASM.
- **Godot:** GDExtension is close to our native module, and EditorPlugin is deferred.
- **Bevy:** `Plugin::build` is our static-link path.

### Effort
About **7 weeks** (range 5–10) of author-plus-agents effort, against the outline's 10. The cut comes from the deferrals and the reuse. Wall clock with the team: about **2 days**.
- **What could make it later:** S2 failing (span slicing in the parser), the dynamic method tier rippling through MCP and Studio tests, and M18 merges colliding over the regenerated editor types.

### As built
#### 6.0a spike S1 (WIT shape, capability granularity)
_(pending)_

#### 6.0b spike S2 (opaque round trip)
_(pending)_

#### 6.1
**Built (2026-12-05):** the new crate `concordia-evolve`, the pure plugin model, with no loading, no dylibs and no wasmtime.
- **`evolve.toml`:** `PluginManifest::parse` reads `[plugin]` (`PluginId`, semver `version`, `concordia` and `evolve_api` ranges, an SPDX `LicenseExpr`, `description`), `[[module]]` (`native|wasm|process`, a plugin-relative `path`, `targets` ⊆ `runtime|editor|tool`), `[dependencies]`, `[capabilities]` (`fs.read|write`, `api.read|mutate`, `assets.import`, `net`; `true`, `false` or a scope list) and `[provides]`. `editor_panels` and `render_passes` are refused with the backlog pointer.
- **`[plugins]`:** `PluginsSection` (`PluginEntry`: `PluginSource::Path|Git { url, rev: GitRev }`, `enabled`, `license_override`) is `concordia-app`'s `Manifest.plugins`, skipped when absent. Nothing loads it yet (6.5b).
- **Resolution:** `resolve(manifests, &Environment)` gives a `Resolution` (load order, each plugin's resolved dependency versions); `check_compat` checks the engine and `EVOLVE_API_VERSION` (0.1.0) ranges. Errors: `Duplicate`, `EngineVersion`, `EvolveApiVersion`, `Missing` (suggests `concordia plugin add`), `Unsatisfied`, `Conflict` (both requirers and ranges) and `Cycle` (the closed path).
- **`evolve.lock`:** `Lockfile` (`parse`, `to_text`, `insert`, `upsert`, `verdict`), `LockEntry`, `Approval`, `Verdict`/`ApprovalReason`, and the pure `approve(lock, id, by, at)` and `grant(lock, manifest, capability, scope)`. `content_hash(dir)` gives a `ContentHash` (`blake3:<hex>`).
- **Licences:** `check_license(id, expr, override)` against `ALLOWED_LICENSES` (= `deny.toml`), giving `LicenseVerdict::Permissive|Overridden`.
- **Tests:** `cargo nextest run -p concordia-evolve --lib --test manifest --test resolve --test lock --test license`: the outline's ten, plus `plugin_id_must_be_vendor_dot_name`, `reserved_extension_points_are_refused_with_the_backlog_pointer`, `missing_dependency_suggests_plugin_add`, `grants_stay_within_the_declared_capabilities`, `content_hash_ignores_target_and_is_order_independent`, `license_allow_list_matches_deny_toml`, the proptest `lockfile_text_roundtrips` and three unit tests. A follow-up after the mutation review added 16 coverage tests (36 in all), among them a pinned content hash checked against the hand-built byte layout, the symlink and non-UTF-8 refusals, precise source errors, the lock writer's key order and the cycle and conflict message shapes. In `concordia-app`: `cargo nextest run -p concordia-app -E 'test(/project::(project_without_plugins_section_is_unchanged|plugins_section_parses_and_refuses_unpinned_git)/)'`.

**Decisions:**
- **Capability names are TOML dotted keys** (`fs.read = [...]` is the table `fs` with key `read`), so `Capabilities` nests `fs`, `api` and `assets`. Writing `fs.read` unquoted is what people type, and the quoted `"fs.read"` key would have been a trap. `false` means not requested; an empty list is refused as ambiguous.
- **One `Capabilities` type for declarations and grants.** `grant` refuses `net` (D2), undeclared capabilities and scopes wider than the declaration (`Scope::covers`).
- **The engine version is a parameter** (`Environment`), with `Environment::current()` using the crate version, so resolution stays pure and testable.
- **The lock's `evolve_api` is the API version the plugin was resolved against** (`EVOLVE_API_VERSION`), not the plugin's range, which the manifest already holds.
- **Conflicts:** with one version per plugin, a dependency version that fails one requirer but satisfies another is a `Conflict` naming both; if it satisfies none it is `Unsatisfied`. Checks run in order: duplicate ids, compatibility, missing dependencies, versions, then cycles.
- **The content hash** domain-tags its input and length-prefixes each path and content, so file boundaries can't be shifted. It skips `target/` and `.git/` **at any depth** (nested crates build there too), and refuses symlinks (they could point outside the hashed tree) and non-UTF-8 names (their hash would differ across platforms).
- **Approval** needs a `human:<name>` actor and an RFC 3339 UTC time; `upsert` keeps grants and the approval, which stays tied to the hash it approved. `Verdict::Approved` needs both the approval and the entry to match the current hash. Full actor validation stays with the caller (6.6a has `Actor`): pulling `concordia-command` into this pure crate would bring Terra.
- **The lock writer is our own** (fixed field order, one-line inline values, sorted keys, every control character escaped), not `toml::to_string`, whose layout can change with the crate version or with `preserve_order` feature unification.
- **SPDX `WITH`:** `X WITH E` passes if `X WITH E` or plain `X` is allowed, since an exception only adds permissions.
- **`[plugins]` paths** must be relative and use `/`, but may use `..` to reach a sibling folder; module paths in `evolve.toml` must stay inside the plugin.
- **Unknown keys get suggestions** by reading serde's stable "unknown field `x`, expected one of …" message from the `toml` error, using `concordia_core::suggest::did_you_mean` (a unit test pins the message shape).
- **Matching Unreal:** `evolve.toml` is the `.uplugin`, module `targets` are Unreal's module types (Runtime, Editor, Program as `tool`), `[plugins]` is per-project enablement, and `[dependencies]` is plugin dependencies. By design we differ with semver ranges, the hash approval and capabilities (ADR-0141). Godot's `.gdextension` and Bevy's `Plugin` have no lockfile or approval.

**Known gaps:** none.

#### 6.2a
_(pending)_

#### 6.2b
**Built (2026-12-06):** the new crate `concordia-evolve-api`, the dynamic method tier in `concordia-api`, and live `tools/list_changed` in `concordia-mcp` (ADR-0140 completed, ADR-0143's dynamic-tier and MCP part).
- **`concordia-evolve-api`** (what plugins link): `Plugin::register(&self, &mut Registrar)`; the `Registrar` builds a `PluginDesc` (holding the script protocol's `ModuleDesc`, plus resources, `MethodDecl`s, `ImporterDesc`s, `GenDesc`s and Studio `StudioFile`s) and keeps the method handlers (`call(method, params, &mut dyn HostApi)`). `component`/`resource`/`system` names need `<plugin-id>.` (D6), methods are `<last segment>.<verb>` (D5), `after`/`before` name namespaced systems (fact 4), `editor_panel`/`render_pass` return `RegisterError::Reserved` with the backlog pointer (D1). `MethodDesc::params::<P>()`/`result::<R>()` generate schemas from reflection. `PluginDesc::to_json`/`from_json` (re-validating) is the ABI/WIT form. `export_plugin!(T)` emits `pub fn plugin() -> Box<dyn Plugin>`; the dylib exports are the empty hook `__export_plugin_dylib_hook!` until 6.3. `EVOLVE_API_VERSION`, `PluginId`/`IdError` and `RESERVED_BACKLOG_ROW` moved here; `concordia-evolve` re-exports them.
- **`concordia-api`:** `MethodRegistry` keeps its static tier and gains `DynMethodInfo` (owned, `invoke: Arc<dyn Fn>`), `register_dyn(owner, info)` (`NotPermitted` naming both owners for a taken name *or MCP tool name*, static or dynamic; `InvalidParams` for a malformed name or a non-object schema), `remove_owner`, `get_dyn`, `lookup`, `all` (`AnyMethod`, static or dynamic, name order), `all_names`, `generation` and `subscribe`. Dispatch tries the static tier first; `schema.get` (index and per-method, adding `owner`) and method-not-found suggestions include dynamic methods.
- **`concordia-mcp`:** `Options::plugins` (from `concordia.toml`'s `[plugins]`) turns on `tools.listChanged` and the relay; `tools/list`, `tools/call`, Studio admission and the method-schema resource read the connected engine's registry, static plus dynamic.
- **Tests:** `cargo nextest run -p concordia-evolve-api --test registrar --test systems` (`registration_is_namespaced_by_plugin_id`, `duplicate_names_within_a_plugin_are_errors`, `reserved_points_are_refused_with_the_backlog_pointer`, `method_schemas_are_generated_from_reflection`, `methods_dispatch_through_the_host_api`, `plugin_desc_roundtrips_through_json`, `registered_components_appear_in_schema_index`, `systems_run_in_their_declared_phase_and_order` at 1 and 8 threads); `cargo nextest run -p concordia-evolve --test resolve -E 'test(api_version_mismatch_fails_before_load)'`; `cargo nextest run -p concordia-api --test dyn_methods` (`dynamic_method_cannot_shadow_a_core_method`, `duplicate_names_across_plugins_are_errors_naming_both`, `dynamic_methods_dispatch_after_the_static_tier_and_join_schema_get`, `registry_lists_static_and_dynamic_methods_in_name_order`); `cargo nextest run -p concordia-mcp --test integration -E 'test(/plugin_tools::/)'` (`core_tool_list_is_unchanged_without_plugins` with hashes pinned on the unchanged adapter, `registered_methods_get_generated_schemas_and_mcp_tools`, `enabling_a_plugin_notifies_tools_list_changed` over an in-process client, `removing_an_owner_removes_its_tools`).

**Decisions:**
- **The change reaches MCP as a registry generation, not an engine event:** a `tokio::sync::watch` counter in the dynamic tier, bumped by `register_dyn`/`remove_owner`. It needs no session, topic or new method, coalesces bursts, and is visible at once through the `Arc<MethodRegistry>` the engine already shares with its handle. `lib.rs` relays the current connection's counter into a server counter (re-subscribing on reconnect, which counts as a change); `tools.rs` forwards that to each client as `notifications/tools/list_changed`. Each step has one job, and rmcp stays in `tools.rs`.
- **`listChanged` only with `[plugins]`** (`Options::plugins`), so a project without plugins keeps a byte-identical `initialize` and `tools/list`; the relay task isn't spawned either.
- **Tool-name collisions count as duplicates** (`txn_undo.to` would become the core tool `txn_undo_to`), so a plugin can't shadow a core tool through the `.` → `_` mapping. Both are `NotPermitted` (−32016), the code for a refused act, not `Internal`.
- **A dynamic method gets its params without `actor`:** the dispatcher resolves the actor into `CallCtx` exactly as for static methods (and requires it for mutating ones); the plugin sees it there, not in its params.
- **A dynamic tool's description is the plugin's text:** there is no reflected type to generate the "Example arguments" line from; `outputSchema` is the declared result schema.
- **`semver`, `thiserror` and a direct `concordia-reflect` dependency** join the brief's minimal list: the re-exported `EVOLVE_API_VERSION` must stay a `semver::Version`, libraries use `thiserror`, and reflection generates method schemas (it is already linked through `concordia-script-protocol`). No engine crate is a dependency.
- **`PluginId` moved with the version** into `concordia-evolve-api`, since the `Registrar` needs it and `concordia-evolve` depends on this crate, not the other way round (no duplicate id parser).
- **Systems are descriptors only;** their bodies run through the script protocol's `run` entry. `systems_run_in_their_declared_phase_and_order` drives a plugin's `ModuleDesc` through `concordia-script`'s `TestBackend` and conformance `Rig`, so the existing host and Terra schedule decide the order; there is no second scheduler.
- **`PluginDesc` lists default to empty** when absent, so a descriptor from an older minor API parses (ADR-0140).
- **Matching Unreal:** modules register what they add at load, through the engine's interfaces; enable is live and tools appear at once (D7, by design). Bevy's `Plugin::build` is our static path (`export_plugin!`); Godot's GDExtension registers through a C interface, as 6.3's `ModuleV2` will.

**Known gaps:** an MCP server *attached* to an engine another process hosts (the editor) builds its registry locally and does not see that engine's dynamic tier, so no plugin tools or `list_changed` there yet; a server that hosts the engine (the gate's) does. Proposed for 6.5b: sync the dynamic tier over the wire from `schema.get` (which lists it) on an engine event.

#### 6.5a
_(pending)_

#### 6.6a
_(pending)_

#### 6.3
_(pending)_

#### 6.4
_(pending)_

#### 6.5b
_(pending)_

#### 6.6b
_(pending)_

#### 6.7a
_(pending)_

#### 6.7b
_(pending)_

#### 6.8 gate
_(pending)_

## Goal & context
**Evolve** is Concordia's plugin system: anyone can extend the engine (new components and systems, importers, Engine API methods and MCP tools, editor panels, render passes, content generators, Studio roles and skills) without forking it. It plays the role Unreal's plugins play, designed from public documentation of the concept only (clean room): a text manifest, versioned extension points, dependency resolution and per-project enablement.

Concordia-specific requirements:
- **AI-first:** every plugin is AI-legible (manifest, `AGENTS.md`, doc-commented reflected types, tests). Plugin-added API methods appear as MCP tools automatically, with generated schemas, so an agent can use a plugin the moment it is enabled.
- **Two forms, one manifest:** **native** Rust plugins (trusted, full power, hot reload in development through M2's tier-1 host, statically linked in shipping builds) and **WASM** component plugins (sandboxed, capability-scoped, portable, deterministic).
- **Text and attribution:** manifests, enablement and the lockfile are text; every world mutation a plugin makes goes through the command log, attributed to a `plugin:<id>` actor.
- **Subscription-first:** no plugin may require an LLM API key. Model-backed plugins (e.g. M3 `concordia-gen` providers) are opt-in by definition.
- **Supply chain:** sources are local paths and git (pinned revisions); a lockfile records content hashes; licenses are checked with the same permissive policy as the engine (ADR-0022), with per-project overrides the user approves. A public registry comes later (backlog).

## Scope / Non-goals
**In scope**
- `evolve.toml` plugin manifest; `[plugins]` in `concordia.toml`; `evolve.lock`.
- Resolution: semver ranges for engine, Evolve API and plugin dependencies; dependency order; cycle and conflict errors with suggestions.
- Extension points (versioned): reflected components and resources, systems in named schedule sets, asset importers, Engine API methods (auto MCP tools), editor panels (web UI bundles), render passes (native only), `concordia-gen` providers, Studio roles and skills.
- Native host (reusing `concordia-script-native`), WASM host (reusing `concordia-script-wasm`) with a capability model.
- Trust: native plugins and capability grants need explicit user approval, recorded in the lockfile.
- Unknown-component preservation: scenes keep components of disabled or missing plugins as opaque values and round-trip them byte for byte (resolves M0 open question 2).
- Tooling: `concordia plugin new|add|remove|list|check|build|package`; Engine API `plugin.*`; a Studio skill "write a plugin".
- Dogfooding: at least one first-party importer and one `concordia-gen` provider move behind Evolve.

**Non-goals (M6)**
- A public registry, marketplace, ratings or payments (backlog).
- Binary plugin distribution (native plugins build from source).
- Untrusted native code (native plugins are trusted code; sandboxing is what the WASM form is for).
- Live unloading of plugins whose components are in use in an open play world (stop, disable, restart; M6 handles edit worlds).

## Dependencies (what must already exist, from which milestone)
| Need | From |
|---|---|
| Reflection and registry, schemas, command log with actors, Engine API, MCP adapter, scene format | M0 |
| Editor shell and panel framework, render graph, asset importer registry | M1 |
| Tier-1 native hot-reload host and C-ABI vtable, WASM component host and WIT world, importer framework | M2 |
| `concordia-gen` provider interface, Studio roles and skills (for those extension points; can land after M3) | M3 |

## Crates, modules & directories (created / touched)
```
crates/concordia-evolve/        manifest, lockfile, resolution, trust, orchestration over the two hosts
crates/concordia-evolve-api/    stable extension-point API for native plugins (the only crate plugins link)
wit/evolve/                     WIT world concordia:evolve/plugin for WASM plugins
crates/concordia-api/           plugin.* methods; plugin-registered methods; unknown-component handling
crates/concordia-scene/         opaque components for missing plugins
crates/concordia-command/       actor kind `plugin` (grammar change, ADR-0011)
crates/concordia-cli/           concordia plugin ...
tools/templates/plugin-native/, tools/templates/plugin-wasm/   templates with AGENTS.md and tests
examples/plugins/               first-party sample plugins (native and WASM) used by tests and the gate
```

## Phases

### Phase 6.1: Manifest, project enablement & resolution
- **Objective:** a pure, fully tested model of plugins and their dependencies, before any loading.
- **Tests first:** `manifest_parses_and_validates_required_fields`; `unknown_manifest_field_is_an_error_with_suggestion`; `engine_and_api_version_ranges_are_checked`; `dependencies_resolve_in_topological_order`; `dependency_cycle_is_reported_with_the_cycle_path`; `conflicting_versions_name_both_requirers`; `git_sources_must_pin_a_revision`; `lockfile_roundtrips_and_records_content_hashes`; `lockfile_mismatch_requires_reapproval`; `non_permissive_plugin_license_is_rejected_unless_overridden`.
- **Implementation notes:** `evolve.toml` (`[plugin] id = "vendor.name"`, `version`, `concordia`, `evolve_api`, `license` SPDX, `description`; `[[module]] kind = "native" | "wasm"`, `path`, `targets = ["runtime", "editor", "tool"]`; `[dependencies]`; `[capabilities]`). `concordia.toml [plugins]` lists enabled plugins and sources. `evolve.lock` pins resolved versions, git revisions, BLAKE3 content hashes and granted capabilities.
- **Done criteria:** tests green; formats documented in `concordia-evolve/AGENTS.md`.

### Phase 6.2: Extension-point API
- **Objective:** one versioned surface that both plugin forms use to register what they add.
- **Tests first:** `registration_is_namespaced_by_plugin_id`; `duplicate_names_across_plugins_are_errors_naming_both`; `api_version_mismatch_fails_before_load`; `registered_components_appear_in_schema_index`; `registered_methods_get_generated_schemas_and_mcp_tools`; `systems_run_in_their_declared_set_and_order`.
- **Implementation notes:** `concordia-evolve-api` exposes a `Plugin` trait and a `Registrar` builder (`component::<T>()`, `system(set, name, f)`, `method::<M>()`, `importer(..)`, `panel(..)`, `render_pass(..)`, `gen_provider(..)`). Plugin API methods are named `<plugin-id-last-segment>.<verb>` and require the plugin prefix to avoid collisions; MCP names follow the usual `.` → `_` rule. The WIT world mirrors the subset that WASM can safely offer (no render passes).
- **Done criteria:** tests green; ADR-0140 (extension-point versioning) written.

### Phase 6.3: Native plugin host
- **Objective:** load trusted Rust plugins in development with hot reload, and link them statically for shipping.
- **Tests first:** `native_plugin_loads_registers_and_unloads`; `native_hot_reload_swaps_systems_at_a_tick_boundary`; `unapproved_native_plugin_is_not_loaded`; `shipping_build_links_enabled_plugins_statically`; `plugin_panic_is_contained_and_reported`.
- **Implementation notes:** reuse `concordia-script-native` (C-ABI vtable, copy-on-load); `concordia plugin build` produces the `cdylib`; approval is stored per plugin and content hash in `evolve.lock`.

### Phase 6.4: WASM plugin host & capabilities
- **Objective:** run untrusted plugins safely and deterministically.
- **Tests first:** `wasm_plugin_registers_components_systems_and_methods`; `ungranted_capability_is_denied_with_the_grant_to_add`; `filesystem_access_is_limited_to_granted_dirs`; `fuel_or_epoch_limit_stops_a_runaway_plugin`; `wasm_plugin_systems_are_deterministic_across_threads`.
- **Implementation notes:** reuse `concordia-script-wasm`; capabilities (`fs.read`/`fs.write` scopes, `net`, `api.read`, `api.mutate`, `assets.import`) map to WASI preopens and host-function gates.

### Phase 6.5: Engine integration
- **Objective:** plugins are first-class in the API, scenes, journal and editor.
- **Tests first:** `plugin_list_enable_disable_over_mcp`; `plugin_mutations_are_journaled_as_plugin_actor`; `scene_with_missing_plugin_components_roundtrips_byte_identical`; `missing_plugin_components_are_reported_not_dropped`; `editor_lists_plugin_panels`; `disable_refuses_while_components_are_in_a_play_world`.
- **Implementation notes:** `plugin.list`, `plugin.enable`, `plugin.disable`, `plugin.reload`, `plugin.check`; actor grammar gains `plugin:<id>` (ADR-0011); opaque components keep their RON text and schema hash.

### Phase 6.6: Tooling & templates
- **Objective:** writing a plugin is a few commands and an agent-friendly template.
- **Tests first:** `plugin_new_native_and_wasm_templates_build_and_pass_their_tests`; `plugin_check_reports_manifest_schema_license_and_capability_problems`; `plugin_package_is_reproducible`.
- **Implementation notes:** templates include `AGENTS.md`, a reflected component, a system, an API method and tests; a Studio skill "write a plugin" (M3 format) drives the flow.

### Phase 6.7: Dogfooding first-party plugins
- **Objective:** prove the extension points on real engine features.
- **Tests first:** existing importer and generator test suites pass unchanged with the features loaded as Evolve plugins.
- **Implementation notes:** move one importer (e.g. glTF or FBX) and one `concordia-gen` provider behind Evolve; later-backlog "optional plugin crate" items (Steamworks, MetalFX/DLSS, relays, local-model providers) become Evolve plugins.

### Phase 6.8: Gate assembly, docs pass

## Milestone gate
`just gate M6` (`tests/gates/m6_*.rs`, no API key, over MCP):
1. `concordia plugin add examples/plugins/hello-native` and `.../hello-wasm`; approve the native one; `evolve.lock` records hashes and grants.
2. Over MCP, the agent sees the plugins' new tools in `tools/list`, spawns entities with plugin components, calls a plugin method; the journal attributes the plugin's own edits to `plugin:<id>`.
3. The WASM plugin's denied capability returns an actionable tool error.
4. Edit the native plugin's system and hot-reload it mid-simulation; the change is visible at the next tick.
5. Disable both plugins; the scene still loads, the plugin components survive a save byte for byte, and `plugin.check` lists them as missing.
6. Live layer (`just gate-live M6`): Claude Code on a subscription writes a small WASM plugin from the template, enables it and uses its tool.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Extension-point churn breaks plugins | Versioned `evolve_api`; deprecation window; ADR-0140; compatibility tests against sample plugins |
| Native plugins are a supply-chain risk | Explicit approval per content hash; source builds only; license policy; WASM as the default recommendation |
| Rust ABI instability for native plugins | Reuse M2's C-ABI vtable; static linking for shipping |
| Name collisions | Plugin-id namespaces for methods, components and schedule sets |
| WASM determinism | Same rules as M2 gameplay WASM (no host time or randomness; seeded inputs) |

## Open questions
1. Should plugin components be namespaced in scene files (`"acme.Health"`) by default, or only on collision?
2. Do editor panels run in the editor's web UI process with a capability bridge, or in an isolated frame?
3. Registry design (index format, signing, yanking) when the backlog item is picked up.

## ADRs to write
- ADR-0011 (design): Evolve plugin system (written with this plan).
- ADR-0140: Extension-point API versioning and stability.
- ADR-0141: Plugin trust, capabilities and the lockfile.
- ADR-0142: Opaque components for missing plugins.

## Effort estimate
| Phase | Estimate |
|---|---|
| 6.1 Manifest & resolution | 1.5 weeks |
| 6.2 Extension-point API | 1.5 weeks |
| 6.3 Native host | 1.5 weeks |
| 6.4 WASM host & capabilities | 1.5 weeks |
| 6.5 Engine integration | 1.5 weeks |
| 6.6 Tooling & templates | 1 week |
| 6.7 Dogfooding | 1 week |
| 6.8 Gate & docs | 0.5 week |
| **Total** | **~10 weeks (8–13)** |

## Proposed convention additions
- Files: `evolve.toml` (plugin manifest), `evolve.lock` (project lockfile), `[plugins]` in `concordia.toml`; plugin sources under `plugins/` in a project by convention.
- Actor kind `plugin:<id>`.
- API methods `plugin.list/enable/disable/reload/check`; plugin-added methods `<plugin>.<verb>`.
- Crates `concordia-evolve`, `concordia-evolve-api`; WIT package `concordia:evolve`.
- ADR block 0140–0159 for M6.
