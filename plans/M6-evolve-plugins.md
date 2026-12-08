# M6: Evolve (plugin system)
Status: **Done (2026-12-06)**. Every step merged (plans #420; 6.1 #421, 6.2a #422, 6.2b #428, 6.3 #431, 6.4 #430, 6.5a #429, 6.5b #436, 6.6a #427, 6.6b #437, 6.7a #433, 6.7b #434, 6.8 #443); gate green on Linux/Vulkan (strict validation); ADRs 0140–0144 accepted; `just check full` skipped by the author's decision; known gaps → M7 7.0p; Mac checks on the pre-release list; see the [Close-out](#close-out-lead-2026-12-06) · Depends on: M0 (reflection, command log, Engine API, MCP), M2 (tier-1 native hot-reload host `concordia-script-native`, WASM component host `concordia-script-wasm`, importer framework); can run in parallel with M3 · Detail level: **Refined (6.0); the Refinement section wins over the outline below** · Estimated effort: ~7 weeks (range 5–10; was ~10), author plus agents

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
Branch `m6/6.0a-spike-wit` (b38dcde8; throwaway, kept on the remote as evidence). Built on wasmtime =51.0.1, wit-bindgen 0.63 and `wasm32-wasip2`, release, with the host on `concordia_script_wasm::engine_config`. Load average was about 10 on 24 cores; medians of 3 runs.

| Measure | A (one world, SDK defaults) | B (core + `include` worlds) |
|---|---|---|
| Guest lines the author writes | 48 | 69 (1.44× A) |
| `.wasm` size (bytes) | 99,427 | 99,365 |
| Instantiate + describe, median of 50 (µs) | 10.95 | 11.22 (1.02× A) |
| Host binding lines | 52 | 87 |

The gated `api-invoke` (ns per call, median of 10⁵ calls; fuel was 321 per call in every case, because the gate runs in the host):

| Gate | Allowed | Denied |
|---|---|---|
| None | 167.9 | — |
| Boolean | 174.7 | 231.2 |
| 5 method globs | 253.6 | 302.2 |

**Decisions:**
- **Shape A** (the author's decision, 2026-12-05). B's guest code is 1.44× A's, so it fails the ≤ 1.2× rule. A's risk is versioning: a component built against an older world fails at load with `no export … found`. The fix is that **the host also loads the previous minor world version (N-1)**, recorded in ADR-0144 and built in 6.4.
- **Scoped grants** (method globs and directory scopes). They cost +79 ns per call over boolean grants, under the ≤ 1 µs bar (ADR-0141). A denial names the exact grant, e.g. `concordia plugin grant hello.wasm api.mutate=entity.spawn`.
- **For 6.4:** fully qualify world names (`concordia:evolve/plugin@0.1.0`). Map `concordia:game` to `concordia_script_guest::wasm::bindings` with `with:`, so its types aren't generated twice. The host's denial message allocation is not metered by fuel.

#### 6.0b spike S2 (opaque round trip)
Branch `m6/6.0b-spike-opaque` (0257f39a; throwaway, kept on the remote as evidence).

| | Files | Canonical today | Method 1 (generic re-emit) byte-identical | Method 2 (span slicing) byte-identical |
|---|---|---|---|---|
| Every tracked `.scene.ron`/`.prefab.ron` | 43 | 29 | 42/43, **29/29 canonical** | 42/43, **29/29 canonical** |
| Proptest, arbitrary canonical scenes | 5,000 | 5,000 | 5,000 | 5,000 |

- **The one miss (both methods)** is `noncanonical.scene.ron`, whose hand comment is replaced by the regenerated header. ADR-0009 documents this, and `fmt` does the same. There were no float, field-order, enum, map or string differences.
- **Method 2's parse cost:** lantern_hall (1.37 MB, release, median of 20 over 3 alternating rounds) goes from 7.5 to 8.6 ms, about +13%.
- **Decision: method 1**, by the approved rule (100% of canonical files). It needs no parser change, and the opaque value stays a tree, so id remapping works on it as it does on JSON. 6.5a builds it (ADR-0142).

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
The `plugin:<id>` actor kind and −32020 `CapabilityDenied`.
- `ActorKind::Plugin` (`plugin`), in `ACTOR_PATTERN`, the parser's kind hint, `Display`/serde and the reflected docs; `Actor::is_plugin`. Plugin ids already fit the name grammar (`[a-z0-9][a-z0-9._-]{0,63}`).
- `ApiErrorKind::CapabilityDenied` (−32020) and `ApiError::capability_denied(plugin, capability, scope)`: `data {kind, plugin, capability, scope?, suggestions: ["concordia plugin grant <id> <capability>[=<scope>]", …]}`.
- `concordia_api::refuse_plugin_actor` guards the wire (`Engine::handle_jsonrpc`, so stdio and WebSocket, `session.open` included) and MCP (`tools.rs`, beside `reject_human`; `concordia mcp --actor plugin:…` fails to start with `StartError::PluginActor`).
- Deliberate snapshot changes (only the actor `pattern` and docs gain `plugin`): 8 insta snapshots (studio method schemas, anim `key_set`/`key_delete` params, rig method schemas, input inject, scripting graph tools, render capture, the M1 MCP screenshot gate) and the regenerated `editor/ui` types (`MethodTxn{History,Undo,UndoTo,Redo}Result.ts`) and `rig.apply.params.schema.json` fixture.
- Studio needed no code change: gates, the director check, question addressees and the role filter compare `ActorKind::Agent` or `is_human`, so a plugin actor never approves; `plugin_actor_cannot_approve_a_task` pins it.

**Decisions**
- **Plugin actors are refused from clients at the transport, not in `Engine::call`.** Why: an agent must not impersonate a plugin, but the plugin host is in-process Rust and records `plugin:<id>` through `Engine::call` (as `api.mutate` grants will) or `CommandLog` (as `script.reload` does); the wire entry point is the one place every remote client passes.
- **The refusal is `ActorMalformed` (−32004) at `/actor`, like `reject_human`.** Why: the same class of mistake (an actor this channel may not use), so clients already handle it; `NotPermitted` is for Studio gates and scopes.
- **The check is one shared function in `concordia-api`, used by the wire and by MCP.** Why: no duplicate functionality; the MCP check sits beside `reject_human` as the brief asks, and calls it.
- **The check is a `plugin:` prefix match on the raw string,** as `reject_human` does. Why: a malformed `plugin:X` is refused either way, and parsing first would make the error depend on the name.
- **`capability_denied` takes plain strings for capability and scope.** Why: the capability vocabulary is 6.4's (the WASM policy); this step only fixes the error's shape. With no scope the suggestion is `concordia plugin grant <id> <capability>` (6.6a owns the CLI grammar).
- **`CapabilityDenied`'s default suggestion stays after the exact grant line.** Why: `ApiError::suggest` puts specific suggestions first, as every kind does; the grant line is `suggestions[0]`.
- **By design, against other engines:** Unreal attributes edits to the user, not a plugin, and has no plugin actor; Godot and Bevy have no attribution. The `plugin:<id>` actor is our deliberate difference (ADR-0011, rule: every mutation is attributed).

#### 6.2b
**Built (2026-12-06):** the new crate `concordia-evolve-api`, the dynamic method tier in `concordia-api`, and live `tools/list_changed` in `concordia-mcp` (ADR-0140 completed, ADR-0143's dynamic-tier and MCP part).
- **`concordia-evolve-api`** (what plugins link): `Plugin::register(&self, &mut Registrar)`; the `Registrar` builds a `PluginDesc` (holding the script protocol's `ModuleDesc`, plus resources, `MethodDecl`s, `ImporterDesc`s, `GenDesc`s and Studio `StudioFile`s) and keeps the method handlers (`call(method, params, &mut dyn HostApi)`). `component`/`resource`/`system` names need `<plugin-id>.` (D6), methods are `<last segment>.<verb>` (D5), `after`/`before` name namespaced systems (fact 4), `editor_panel`/`render_pass` return `RegisterError::Reserved` with the backlog pointer (D1). `MethodDesc::params::<P>()`/`result::<R>()` generate schemas from reflection. `PluginDesc::to_json`/`from_json` (re-validating) is the ABI/WIT form. `export_plugin!(T)` emits `pub fn plugin() -> Box<dyn Plugin>`; the dylib exports are the empty hook `__export_plugin_dylib_hook!` until 6.3. `EVOLVE_API_VERSION`, `PluginId`/`IdError` and `RESERVED_BACKLOG_ROW` moved here; `concordia-evolve` re-exports them.
- **`concordia-api`:** `MethodRegistry` keeps its static tier and gains `DynMethodInfo` (owned, `invoke: Arc<dyn Fn>`), `register_dyn(owner, info)` (`NotPermitted` naming both owners for a taken name *or MCP tool name*, static or dynamic; `InvalidParams` for a malformed name or a non-object schema), `remove_owner`, `get_dyn`, `lookup`, `all` (`AnyMethod`, static or dynamic, name order), `all_names`, `generation` and `subscribe`. Dispatch tries the static tier first; `schema.get` (index and per-method, adding `owner`) and method-not-found suggestions include dynamic methods.
- **`concordia-mcp`:** `Options::plugins` (from `concordia.toml`'s `[plugins]`) turns on `tools.listChanged` and the relay; `tools/list`, `tools/call`, Studio admission and the method-schema resource read the connected engine's registry, static plus dynamic.
- **Tests:** `cargo nextest run -p concordia-evolve-api --test registrar --test systems` (`registration_is_namespaced_by_plugin_id`, `duplicate_names_within_a_plugin_are_errors`, `reserved_points_are_refused_with_the_backlog_pointer`, `method_schemas_are_generated_from_reflection`, `methods_dispatch_through_the_host_api`, `plugin_desc_roundtrips_through_json`, `registered_components_appear_in_schema_index`, `systems_run_in_their_declared_phase_and_order` at 1 and 8 threads); `cargo nextest run -p concordia-evolve --test resolve -E 'test(api_version_mismatch_fails_before_load)'`; `cargo nextest run -p concordia-api --test dyn_methods` (`dynamic_method_cannot_shadow_a_core_method`, `duplicate_names_across_plugins_are_errors_naming_both`, `dynamic_methods_dispatch_after_the_static_tier_and_join_schema_get`, `registry_lists_static_and_dynamic_methods_in_name_order`); `cargo nextest run -p concordia-mcp --test integration -E 'test(/plugin_tools::/)'` (`core_tool_list_is_unchanged_without_plugins` with hashes pinned on the unchanged adapter and re-pinned after merging 6.2a, whose actor docs changed the tool list, `registered_methods_get_generated_schemas_and_mcp_tools`, `enabling_a_plugin_notifies_tools_list_changed` over an in-process client, `removing_an_owner_removes_its_tools`).

**Decisions:**
- **The change reaches MCP as a registry generation, not an engine event:** a `tokio::sync::watch` counter in the dynamic tier, bumped by `register_dyn`/`remove_owner`. It needs no session, topic or new method, coalesces bursts, and is visible at once through the `Arc<MethodRegistry>` the engine already shares with its handle. `lib.rs` relays the current connection's counter into a server counter (re-subscribing on reconnect, which counts as a change); `tools.rs` forwards that to each client as `notifications/tools/list_changed`. Each step has one job, and rmcp stays in `tools.rs`.
- **`listChanged` only with `[plugins]`** (`Options::plugins`), so a project without plugins keeps a byte-identical `initialize` and `tools/list`; the relay task isn't spawned either.
- **Tool-name collisions count as duplicates** (`txn_undo.to` would become the core tool `txn_undo_to`), so a plugin can't shadow a core tool through the `.` → `_` mapping. Both are `NotPermitted` (−32016), the code for a refused act, not `Internal`.
- **Reading the live registry never waits on a reconnect.** `tools/list`, `tools/call`'s lookup and `resources/read`'s method check read the connected engine's registry, since the list must reflect the live engine (its dynamic tier). Before, `tools/list` answered from a local registry with no lock. The connection mutex is held for a whole reconnect (attach or host, which has no bound of its own), so `current_methods` takes it with `try_lock` and, when a reconnect holds it, answers from the static set: the engine being attached or hosted is new and has no dynamic methods yet, and `list_changed` fires when the reconnect finishes. No added wait, so no timeout constant. A tool call still waits for its connection as before 6.2b (`connection()`), unchanged. Pinned by `tests::listing_methods_never_waits_for_a_reconnect`.
- **A dynamic method gets its params without `actor`:** the dispatcher resolves the actor into `CallCtx` exactly as for static methods (and requires it for mutating ones); the plugin sees it there, not in its params.
- **A dynamic tool's description is the plugin's text:** there is no reflected type to generate the "Example arguments" line from; `outputSchema` is the declared result schema.
- **`semver`, `thiserror` and a direct `concordia-reflect` dependency** join the brief's minimal list: the re-exported `EVOLVE_API_VERSION` must stay a `semver::Version`, libraries use `thiserror`, and reflection generates method schemas (it is already linked through `concordia-script-protocol`). No engine crate is a dependency.
- **`PluginId` moved with the version** into `concordia-evolve-api`, since the `Registrar` needs it and `concordia-evolve` depends on this crate, not the other way round (no duplicate id parser).
- **Systems are descriptors only;** their bodies run through the script protocol's `run` entry. `systems_run_in_their_declared_phase_and_order` drives a plugin's `ModuleDesc` through `concordia-script`'s `TestBackend` and conformance `Rig`, so the existing host and Terra schedule decide the order; there is no second scheduler.
- **`PluginDesc` lists default to empty** when absent, so a descriptor from an older minor API parses (ADR-0140).
- **Matching Unreal:** modules register what they add at load, through the engine's interfaces; enable is live and tools appear at once (D7, by design). Bevy's `Plugin::build` is our static path (`export_plugin!`); Godot's GDExtension registers through a C interface, as 6.3's `ModuleV2` will.

**Known gaps:** an MCP server *attached* to an engine another process hosts (the editor) builds its registry locally and does not see that engine's dynamic tier, so no plugin tools or `list_changed` there yet; a server that hosts the engine (the gate's) does. Proposed for 6.5b: sync the dynamic tier over the wire from `schema.get` (which lists it) on an engine event.

#### 6.5a
**Built (2026-12-06):** opaque components for missing plugins (ADR-0142, completed; stays Proposed). M0 open question 2 (unknown components) is resolved.
- **`concordia-scene`:** `OpaqueComponent { name, plugin: PluginId, value: OpaqueValue }` and `OpaqueValue`/`OpaqueBody`, an owned mirror of the syntax kinds that keeps source field order and number tokens verbatim. `EntityDoc.opaque` (and `EntityDoc::new`). `ReadOptions` (known plugin ids; the default is none) with `read_scene_with`/`read_prefab_with`; an unregistered `<known-id>.<Type>` becomes opaque (the longest known id wins), every other unknown name keeps `UnknownComponent` with did-you-mean. The writer merges typed and opaque components in sorted-name order and prints opaque ones with the generic printer ported from S2. `load_into_world`/`snapshot_world` move them through the world's `OpaqueTable`; `opaque_components(world, id)`; `OpaqueValue::remap`, `OpaqueComponent::remapped`/`store_op`/`to_json`/`from_json`; `instantiate_prefab` appends one `EditOp::Opaque` per opaque component after its spawns. `SceneError::InvalidOpaque`.
- **`concordia-terra`:** `OpaqueTable`, a world resource (entity → name → JSON), hashed into `state_hash`/`state_digest` (`@opaque`) only when non-empty.
- **`concordia-command`:** `EditOp::Opaque { id, component, value }` (refused for a missing entity or a registered component); `Despawn`'s inverse restores the entity's opaque entries.
- **`concordia-api`:** `EngineConfig.known_plugins`, `Engine::scene_read_options`; `scene.open` reads with them; `entity.duplicate` copies opaque entries with remapped references; `component.set|patch|add|remove` on an opaque name return `NotPermitted` naming the plugin; `component.get` returns `{opaque: true, plugin, ron}`.
- **`concordia-app`:** `Project::known_plugins()` (`[plugins]` ids, enabled or not, plus `evolve.lock` ids, via 6.6a's `EVOLVE_LOCK`) fills `EngineConfig.known_plugins`. **`concordia-assets`:** `prefab_doc_with`, used by `prefab.instantiate`.
- **S2's numbers** (method 1, generic re-emit): 29/29 canonical repo scenes and prefabs, 5,000/5,000 proptest scenes byte-identical; the only difference anywhere was the regenerated header comment of `noncanonical.scene.ron`, which `concordia fmt` changes too.
- **Tests:** `cargo nextest run -p concordia-scene --test opaque --test proptest_roundtrip -E 'test(opaque)'` (`scene_with_missing_plugin_components_roundtrips_byte_identical`, `unknown_non_plugin_component_is_still_an_error`, `reenabled_plugin_component_becomes_typed_again`, `no_known_plugins_reader_is_unchanged`, `prefab_opaque_components_are_copied_with_remapped_references`, the proptest `opaque_values_roundtrip` and four more); `-p concordia-command --test opaque` (incl. `empty_opaque_table_leaves_state_hash_unchanged`); `-p concordia-api --test opaque` (`opaque_component_survives_duplicate_and_prefab`, `setting_an_opaque_component_names_the_missing_plugin`, `despawn_and_undo_restore_opaque_components`, `opaque_components_are_not_writable_in_play`, the save round trip); `-p concordia-app --test integration -E 'test(/^opaque::/)'`.

**Decisions:**
- **Method 1, the generic re-emit** (S2's rule: 100% of canonical files). No parser change, and the value stays a tree, so ids remap on it as on JSON.
- **The side table is a Terra world resource changed through `EditOp::Opaque`,** not a field of `OpenScene` as the brief sketched: undo, redo, despawn and journal replay see only the world, so a table outside it could not be restored. It lives in `concordia-terra` (re-exported by `concordia-command`) so the state hash can include it.
- **Opaque values feed the state hash when there are any:** a hand edit of an opaque value then makes a resumed journal `stale` instead of silently restoring undo history over different data, and replays compare them too. Sorted by entity then name, as compact JSON; an absent or empty table adds nothing, so every world without plugins (and `m1_gate_state_hash`) hashes exactly as before.
- **The table stores the component as JSON** (`OpaqueComponent`'s serde form), because `concordia-command`/`concordia-terra` cannot depend on `concordia-scene`. JSON coming back in is checked: the name must be `<plugin>.<Type>`, and the value must print and re-parse as itself, so a forged journal entry cannot inject scene text.
- **`PluginId` is `concordia-evolve`'s** (no cycle: it depends only on `concordia-core`).
- **Every `[plugins]` id is known, enabled or not,** plus `evolve.lock`'s: a disabled plugin's components become opaque at the next `scene.open` (D7). A broken `evolve.lock` is a project error naming the file. The lock file name is 6.6a's `EVOLVE_LOCK`.
- **`NotPermitted` (−32016)** for writes, with `data.plugin`/`data.component` and only the plugin suggestions (the kind's Studio default is dropped). **`component.remove` is refused too:** opaque components are read-only (D6); edit the file or enable the plugin to drop one.
- **`component.get` shows `{opaque: true, plugin, ron}`** inside `value`, so no result schema, generated editor type or `tools/list` changes.
- **Templates refuse plugin components** (`UnknownComponent`): a template is a recipe for spawning, and a missing plugin's component can't be spawned meaningfully; scenes and prefabs keep them, templates don't.
- **A malformed opaque value is `ValueInvalid` (−32003)** with `data.component`, raised when the scene is written (`scene.text`/`scene.save`). `scene.open` cannot produce one: values parsed from text are valid by construction; only a forged `EditOp::Opaque` can store a bad one.
- **A registered type that is not a component doesn't hide a plugin component** of that name: it stays opaque.
- **The longest known id owns a name** (`acme.hello.extra.X` with both `acme.hello` and `acme.hello.extra` known).
- **Play:** the play world clones the table (reads and hashes match); processors never see it, and play writes to opaque names are refused.
- **Other engines:** the plugin-scoped name follows Unreal's module-scoped class paths (D6). Godot 4 is the closest match: a node or resource of a missing GDExtension class loads as `MissingNode`/`MissingResource` and keeps its properties. Bevy's scene deserializer refuses unregistered types. Keeping the value read-only and byte-identical is our approved design (D6).

**Known gaps:** none. **Left for later:** `concordia fmt` still reads without known plugins (a scene with plugin components fails `fmt` until 6.6a/6.5b passes the project's ids); `scene.info.components_in_use` and `entity.get` don't list opaque names yet (useful for 6.5b's `plugin.check`).

#### 6.6a
**Built (2026-12-06):** `concordia plugin add|remove|list|check|approve|grant|revoke` (`crates/concordia-cli/src/cmd/plugin.rs`), which only parses and prints; the work is `concordia-evolve`'s new `project` module.
- **`PluginProject`** (`open`, `save`, `path_source`, `add` → `AddReport`, `remove`, `approve`, `grant`, `revoke`, `list` → `PluginRow`) works in memory over `concordia.toml`'s text, `[plugins]` and `evolve.lock`; `save` writes both (the lock through `Lockfile::to_text`). A refused operation writes nothing.
- **`[plugins]` edits** (`with_plugin`, `without_plugin`, `plugins_section`) go through `toml_edit`, so comments, spacing and key order survive.
- **`check_project(root, only, extra)`** returns `Problem`s (`Severity`, `ProblemKind` manifest|schema|license|capability|lock|resolution|project|tool_size), each with a suggestion; `check` exits 1 on errors. The named hook for 6.5b's tool-size warnings is the `PluginCheck` trait, fed by the CLI's `extra_checks()`.
- **Helpers:** `parse_grant`, `grant_line`, `Scope::union`/`without`/`cli_text`, `project_relative`, `git_checkout_dir`, `read_manifest`, `rfc3339_utc`.
- **Guide:** `docs/guides/plugins.md` (CLI section). ADR-0141 gains a "CLI (6.6a)" section.
- **Tests:** `cargo nextest run -p concordia-cli --test plugin_cli` (the brief's nine plus `add_git_source_pins_the_revision`), `cargo nextest run -p concordia-evolve --test project` (six: format-preserving edits and their round trip, in-place replacement, grant parsing, scope arithmetic, RFC 3339 times, relative paths), and the CLI unit test `slug_lowercases_and_joins_with_dashes`.

**Decisions:**
- **`concordia plugin new` moves to 6.6b**, with the templates, so it isn't written twice.
- **The logic lives in `concordia-evolve`, not the CLI**, so 6.5b's `plugin.check`/`plugin.list` methods reuse `check_project` and `PluginProject::list` instead of duplicating them.
- **`toml_edit` 0.25 joins the workspace** (`parse` and `display` only). It was already in `Cargo.lock` through `proc-macro-crate`, so no new crate is downloaded. A new `[plugins]` goes at the end, after the file's trailing comments; removing the last entry removes the table and gives its leading comments back, so add-then-remove restores the file byte for byte.
- **The CLI writes `concordia.toml` directly, not through `Engine::write_text`.** No engine runs for a CLI command; D7's undoable, attributed edit applies to engine-side enable and disable (6.5b). The guide says to run it with the editor closed.
- **`add` resolves before writing** and refuses a plugin whose dependency the project lacks (`ResolveError::Missing`, which suggests `plugin add`). Dependencies are added first, as Unreal requires them enabled. Re-adding updates the entry, keeps grants, and keeps an approval only for an unchanged hash. Other locked plugins get their resolved dependency versions refreshed, but never their hashes.
- **`add --license-override "<reason>"`** records the override in `[plugins]` and the lock. Without it a licence outside the policy can't be added at all, since `add` writes nothing on refusal.
- **Git sources** are fetched with the `git` command (no network library) into `.concordia/evolve/git/<rev>`, which is git-ignored by `concordia new`, then checked out detached and verified at the pinned revision. A URL starting with `-` is refused and `--` separates it, so no URL can inject git options. 6.5b finds the checkout with `git_checkout_dir`.
- **Grant grammar:** `<capability>[=<item>,…]`. Without `=` it grants what the manifest declares; `=true` grants everything. Items are sorted, and a directory's trailing `/` is dropped, so 6.2a's −32020 suggestion `fs.read=assets/` works as printed. Grants add up (`Scope::union`), since each denial suggests one item. `revoke` takes back a capability or some items; taking items out of a `true` grant is refused, because "everything except X" can't be written.
- **Approver:** `human:` plus the slugged `git config user.name` (lowercase ASCII letters and digits, other runs as `-`), else `$USER`, validated with `Actor::new(ActorKind::Human, …)`. There is no flag (clap rejects `--by`). `approve` approves the content on disk now, re-locking a changed hash first, and prints the hash.
- **No detection of agent shells.** The boundary is that no Engine API method or MCP tool exists, which a test proves. An agent with a shell can still run the CLI, so a Studio `pre-tool-use` rule denying `concordia plugin approve|grant|revoke` would be the next guard; it is left to the lead.
- **`approve_is_refused_over_mcp` passes from the start:** it guards an absence, through the binary (`schema --project` index and MCP `tools/list` plus `tools/call plugin_approve` on a `concordia new` project).
- **"Schema" problems are `[provides]` naming:** components `<id>.<Type>` (D6) and methods `<last-segment>.<verb>` (D5). The reflected schema itself exists only once 6.5b loads the plugin. `check` also reports resolution problems and, as warnings, grants on plugins without WASM modules and lock entries the project no longer lists.
- **An unapproved native plugin is a `check` error**, since it won't load. `list` shows `not required` for plugins without native modules.
- **`remove` keeps the plugin's files** and also clears lock-only (stale) entries. Dependents come from the plugins' manifests and lock entries.
- **`rfc3339_utc` is ours** (Hinnant's public-domain `civil_from_days`): the workspace has no date-time crate, and a 20-line function beats a dependency.
- **Matching other engines:** Unreal enables plugins per project in the `.uproject` (its editor's plugin browser edits that file), and our `[plugins]` plus `concordia plugin add` is the analogue. Approval and grants are by-design differences (ADR-0141). Godot enables editor plugins in `project.godot` and loads any `.gdextension` without approval; Bevy plugins are Cargo dependencies. Neither has a lock or grants.

**Known gaps:** none.

#### 6.3
**Built (2026-12-06):** the native plugin host: ABI `ModuleV2`, the approval gate, hot reload, the static link and `examples/plugins/hello-native` (ADR-0141's native-approval part).
- **`concordia-script-abi`:** a second table symbol `concordia_module_v2` (`TABLE_V2_SYMBOL`, `TABLE_V2_VERSION` = 2). `ModuleV2` is V1's fields plus `call(method, len, params, len, host: *const HostV1, out)`. `HostV1 { ctx, invoke, log, free }` is the host's callback table, lent for one call. `EntryV2`, `guest::table_v2`, `guest::HostCalls`, `export_entry_v2!` and `export_table_v2!`. A panic in `call` is `STATUS_ERROR` with `{"kind": "panicked", "message"}` (`PANICKED_KIND`); a non-UTF-8 method is `bad_call`. `ABI_VERSION` stays 1.
- **`concordia-script-native`:** `read_table` prefers V2 and falls back to V1; `NativeModule::{table_version, describe_json, call}`, `CallHost`, `CallError`; a V2 `describe` is read through its `module` key. `NativeBackend::link_value`. All host-side `unsafe` (the callback trampolines included) stays in `backend.rs`.
- **`concordia-script`:** `LinkedModule` and `TestBackend::link_value(name, Arc<dyn LinkedModule>)`, so a plugin object links through `ModuleSource::Linked`; `link::<M>` is now a `LinkedModule` of `M`'s function pointers (no new bounds). The conformance `Rig::with_loaded(host, registry, ..)` runs a host loaded elsewhere.
- **`concordia-script-guest`:** `native::AdapterV2<M>`, a script module on the V2 table (the conformance fixture's `abi_v2` build).
- **`concordia-evolve-api`:** `Plugin::run(&self, system, &mut RunCtx)` (default: no systems), `run_plugin`, `PluginError::Panicked { message }` and a JSON wire form in which every variant is an object with a `kind` (`invalid_params {message}`, etc.), and `export_plugin!(T, "<id>")`, which adds `PLUGIN_ID` and, under the plugin crate's `dylib` feature, the V2 exports (`dylib::Adapter`). The one-argument form refuses `dylib` with a compile error.
- **`concordia-evolve`:** `NativeHost` (`new`, `link`, `load`, `load_linked`, `reload`, `loaded_libraries`), `NativePlugin` (`id`, `desc`, `host`, `call`, `register_methods`, `unload`), `PluginDir`, `HostError` (`to_api_error`), `PluginCaller`, `EngineHost`; `plan_native_build`/`build_native_plugin`. `PluginProject::dir_of(id)`.
- **`concordia-cli`:** `concordia plugin build <id> [--target-dir]` (6.6a merged first).
- **`examples/plugins/hello-native`** (`concordia.hello-native`, MIT OR Apache-2.0; a workspace member like `examples/*/scripts/*`): `Greeter { greeting, count }`, `concordia.hello-native.count` (`PostPhysics`, +1 per tick; +2 with `v2`), `hello-native.greet` (mutating: `entity.spawn` through `HostApi::invoke`); `v2` also adds `hello-native.wave`. `just native-fixtures` builds `hello_native`, `hello_native_v2`, `fault_plugin`, `fault_plugin_describe_panic` and `conformance_guest_abi2`; `just hello-native-build` copies the library to `build/` (git-ignored) for the gate.
- **Tests:** `cargo nextest run -p concordia-script-abi --test abi_v2` (V2 describe/run/call through the exported symbols, host callbacks, panic → `panicked`); `cargo nextest run -p concordia-script-native --test abi_v2 --test conformance_v2` (`v1_script_modules_still_load`, `v2_table_is_preferred_and_describes_through_its_module_key`, and the whole `conformance_suite!` through the V2 table, `script_processors_hash_identically_at_1_and_8_threads` included); `cargo nextest run -p concordia-evolve --lib --test native_host` (`native_plugin_loads_registers_and_unloads`, `native_hot_reload_swaps_systems_at_a_tick_boundary`, `unapproved_native_plugin_is_not_loaded`, `tampered_plugin_is_refused_until_reapproved`, `shipping_build_links_enabled_plugins_statically`, `plugin_panic_is_contained_and_reported`, `plugin_methods_register_in_the_dynamic_tier`, `plugin_systems_hash_identically_at_1_and_8_threads`, and the two `build::tests`); `cargo nextest run -p hello-native`; `cargo nextest run -p concordia-evolve-api --lib -E 'test(every_plugin_error_roundtrips)'`; `cargo nextest run -p concordia-cli --test plugin_cli -E 'test(plugin_build)'` (a stand-in cargo through `CARGO`). All need `just native-fixtures`. The existing script suites are unchanged and green.

**Decisions:**
- **`call` takes the host's callback table as an argument on every call,** not once on first call (the brief's sketch). Why: the guest then holds no global state (the source check forbids it in plugin code, and the glue would need a `static`), and the table's lifetime is exactly the call, so a stale host can't be reached.
- **System bodies are `Plugin::run(&self, system, &mut RunCtx)`, a provided method** (default: no systems). Why: `Box<dyn Plugin>` must carry the bodies for the static link, the dylib glue needs the same code, and a defaulted method keeps every 6.2b plugin compiling. `concordia-evolve-api` now depends on the guest SDK (`concordia-script-guest`, not an engine crate) for `RunCtx`.
- **`export_plugin!(T, "<id>")`:** a dylib's `describe` needs the id before any host input, so the id is a macro argument (also emitted as `PLUGIN_ID`). The one-argument form stays static-only and is a compile error under `dylib`, so a dylib can't silently ship without exports.
- **The plugin object is rebuilt (`T::default()`) for every `run` and `call`** and the `Registrar` for every `call`. Why: plugins, like modules, keep no state between runs; calls are rare (agent actions).
- **Error JSON is `PluginError`'s own serde shape** (`{"kind": ...}`), through a private wire enum so tuple variants (`InvalidParams(String)`) serialize as `{"kind", "message"}` (internally tagged serde refuses newtype strings); the ABI glue's contained panic is `{"kind": "panicked", "message"}`, which is `PluginError::Panicked`. The ABI crate knows only `kind`. At the merge with 6.4, which built the same shape independently (`Wire`, `to_json`/`from_json`), one form was kept: 6.4's `Wire` plus `panicked`, with the native glue using `to_json`/`from_json` too, and one round-trip test over every variant. `WasmPlugin::run` and `Plugin::run` were the same method, so it is now only `Plugin::run`, whose default is 6.4's `unsupported` answer.
- **The static path is `TestBackend::link_value`/`NativeBackend::link_value` with a `LinkedModule` value,** not a second runner. `link::<M>` became a `LinkedModule` of `M`'s function pointers, so no `'static` bound leaks into existing callers.
- **The host lives in `concordia-evolve`,** which now depends on `concordia-api` (the dynamic tier), `concordia-script`, `concordia-script-native` and `concordia-terra`. The model types stay pure; nothing loads until `NativeHost` is called. No new `unsafe` there.
- **The approval records the built library's own hash (`approved.library_hash`),** and the host loads only a copy with that hash. Why: the content hash skips `target/`, so a module path there left the binary unapproved (found by the mutation review). A second hash beat forcing the module path into the hashed tree, because it covers any module path and keeps `target/` out of source hashing. The field is optional, so lock format 1 still reads; absent means no library approved (`LibraryNotApproved`). Every rebuild needs `concordia plugin approve`, which D3 already requires for any change.
- **Bytes loaded = bytes approved:** the library is copied first (`NativeBackend::stage`). The copy is hashed and checked, and that same copy is loaded (`load_staged`). A swap after the content check is refused or never read. `NativeHost::on_stage` (`LoadStage::{Hashed, Copied}`) is the seam that tests this without sleeps.
- **Hot reload re-approves and re-registers methods only if their declarations changed;** the registered closures read the current build through a shared slot, so an unchanged method list doesn't fire `tools/list_changed`.
- **Plugin method edits are `plugin:<id>`:** `EngineHost` sets `actor` on mutating calls only (read methods take no actor), so the journal attributes them. Native plugins are not capability-gated (trusted, approved); faults and logs keep the script host's `script:<id>` attribution.
- **Linked (shipping) plugins skip the approval gate:** they were compiled into the binary, which is the trust decision (as D4's pinned dogfood plugins).
- **`concordia plugin build <id>`** runs `cargo build -p <crate> --features dylib` and copies the cdylib to the module path; cargo's output defaults to the plugin's `target/`, which the hash skips. It prints the `approve` line, because the new library changes the hash. Approval stays a separate human step.
- **hello-native's id is `concordia.hello-native`** (the brief's; it fits the grammar); its method is `hello-native.greet` (D5). It is a workspace member through `examples/plugins/*`, as `examples/*/scripts/*` are. **The gate needs** `just hello-native-build` (the library in `examples/plugins/hello-native/build/`), then `plugin add` and `approve`.
- **Determinism:** the conformance suite itself runs through the V2 table (the conformance module's `abi_v2` build exports both tables), and the plugin's own systems hash identically at 1 and 8 threads and statically against dylib.
- **Matching other engines:** a native plugin module is Unreal's plugin module (descriptor, module type, per-project enablement); Unreal has no hash approval and no live reload of plugin modules' registrations (by design, D3/D7). Godot's GDExtension is the closest shape (a C entry table the engine loads); Bevy's `Plugin::build` is our static link.

**Known gaps:** none against the step's bars. Open for 6.5b: the engine module that calls `NativeHost` from `[plugins]` (enable/disable, `plugin.reload`) and drops a disabled plugin's processors at the next play.

#### 6.4
**Built (2026-12-06):** the WASM plugin host (ADR-0144 completed, ADR-0141's WASM part).
- **The world** `wit/concordia-evolve/world.wit` (`concordia:evolve/plugin@0.1.0`, shape A): imports `concordia:game/host` (`log`) and `concordia:evolve/host` (`plugin-id`, `api-invoke`); exports `describe-plugin`, `call-method`, `import-asset`, `generate` and `run` (on `concordia:game`'s batch types).
- **The guest SDK** is `concordia-evolve-api`'s `wasm` feature: `WasmPlugin` (`import_asset`, `generate`, each defaulting to `unsupported: this plugin does not provide <export>`; `run` was folded into 6.3's `Plugin::run`, same default, when 6.3 merged), and `export_plugin!` emitting the world's exports on `wasm32` through a new `__export_plugin_wasm_hook!`. `PluginError` gains `Unsupported` and `CapabilityDenied` and a JSON form (`to_json`/`from_json`) every variant survives; `HostApi` gains `mutates(method)` (default `None`); `ImportedAsset`/`ImportedArtifact` are the importer result.
- **The policy** is `concordia-evolve::Policy` (`from_lock`, `check_api`, `check_importer`, `check_net`, `dirs`), `Denial` (`grant_line`, into `PluginError::CapabilityDenied`) and `glob_matches`. `grant` now checks coverage per capability (`Capability::covers`): a declared glob covers what it matches, a directory its subdirectories, so a denial's suggested grant is always grantable. `fs.*` scopes take `*` only as a trailing `/**`.
- **The host** is `concordia-script-wasm`'s `WasmBackend::load_plugin(wasm, PluginConfig { root, policy, world })` → `PluginComponent` (`describe_plugin`, `call_method(.., &mut dyn HostApi)`, `import_asset`, `generate`; `ScriptModule` for its systems). Same engine, pool, fuel and DDC as gameplay modules; each export call is a fresh fuelled instance with sandboxed WASI (no network) plus preopens of the granted directories. `api-invoke` checks the policy in the host, then sets `actor = plugin:<id>` on mutating calls (strips it from reads) and calls the caller's `HostApi`.
- **`examples/plugins/hello-wasm`** (`concordia.hello-wasm`): `Counter`, the seeded `count` system, `hello-wasm.spawn_counter` (`entity.spawn` via `api-invoke`) and `hello-wasm.noise` (seeded WAV noise); `evolve.toml` declares `api.mutate = ["entity.*"]`, `fs.read = ["assets/hello/**"]` and `net = true`. The fixture `tests/fixtures/script/evolve-probe-guest` (`concordia.probe`) probes calls, files, fuel, the network (TCP, UDP, DNS), the environment, stdin and its systems (`burn`, `spin`, `invoke`, called directly); `tests/fixtures/script/evolve-impostor-guest` describes itself under another id. `just wasm` builds them (into `target/wasm-fixtures`) and copies `hello_wasm.wasm` to `examples/plugins/hello-wasm/build/` (git-ignored), the module path in its `evolve.toml`. **The gate needs `just wasm` first.**
- **Tests:** `cargo nextest run -p concordia-script-wasm --test plugin` (the twelve: `wasm_plugin_registers_components_systems_and_methods`, `ungranted_capability_is_denied_with_the_grant_to_add`, `filesystem_access_is_limited_to_granted_dirs`, `fuel_limit_stops_a_runaway_plugin`, `wasm_plugin_systems_are_deterministic_across_threads`, `net_grant_is_refused_in_m6`, `api_mutate_is_journaled_as_plugin_actor`, `scoped_grant_allows_only_matching_methods`, `unsupported_export_answers_clearly`, `previous_minor_world_version_loads`, `older_world_version_is_refused_naming_both`, `wasm_gen_provider_is_deterministic`; plus, from the mutation review, `hand_edited_fs_grants_outside_the_project_are_refused_at_load`, `whole_project_fs_grants_preopen_the_project_as_dot`, `importer_gate_denies_without_assets_import_and_by_name`, `a_plugin_describing_another_id_is_refused`, `wasi_has_no_udp_dns_environment_or_stdin`, `plugin_systems_fault_cleanly_and_cannot_invoke`, `a_host_without_mutates_counts_every_method_as_mutating`, `previous_minor_plugin_reaches_api_invoke`); unit tests `-p concordia-script-wasm --lib` (world versions, actor attribution), `-p concordia-evolve --lib` (globs, dirs, lock re-validation, importers) and `--test lock` (`coverage_is_per_item_and_stops_at_directory_boundaries`, `a_star_inside_a_directory_scope_is_refused`), `-p concordia-evolve-api --lib` (`every_error_roundtrips_through_json`); `cargo nextest run -p hello-wasm` (the plugin natively).

**Decisions:**
- **Descriptors, params and errors cross as JSON** (`PluginDesc::to_json`, the native ABI's form): one validator for both hosts and a small WIT. Only `run` keeps typed records (the gameplay batch types, mapped with `with:` so they're generated once per side).
- **The plugin id comes from the host** (`plugin-id`), not the guest: the lock's id is the authority, and a guest that describes itself under another id is refused at load.
- **N-1: bindings are kept per version** (`plugin/v0_1.rs`, a `Pre` enum) rather than adapted dynamically: typed calls, and adding 0.2 is one module. The component's version is read from its `concordia:evolve/host@<v>` import (the SDK always imports it). With only 0.1.0 in existence, the tests **pretend the host speaks 0.2.0** (0.1.0 loads as N-1) **and 0.3.0** (0.1.0 is refused naming both) through `PluginConfig::world`; no synthetic WIT is shipped.
- **The guest SDK lives in `concordia-evolve-api` behind `wasm`**, so a plugin still links one crate; `WasmPlugin` sits beside `Plugin::register` (registration stays one code path for native and WASM), and systems run through `concordia-script-guest`'s `run` (no second batch conversion).
- **The gate sits in the host's `api-invoke`**, before the engine: no fuel spent, and the engine never sees a denied call. An unknown method counts as mutating. `api.mutate` does not imply `api.read` (separate scopes, as granted). `asset.import` needs `assets.import`, not `api.mutate`.
- **Attribution is the host's:** mutating params get `actor = plugin:<id>`, overwriting any guest value; reads lose `actor`. 6.5b's engine `HostApi` is then a plain `Engine::call`.
- **`api-invoke` reaches the caller's borrowed `HostApi`** (6.5b's runs inside `Engine::call` with `&mut Engine`) through `HostSlot`, a lifetime-erased pointer set for one export call and cleared before the borrow ends (Wasmtime store data must be `'static + Send`). Two small documented `unsafe` blocks plus `unsafe impl Send`; the alternative, an owned `'static` host, can't reach `&mut Engine`.
- **Only `call-method` reaches a host.** Systems change the world through run output (determinism); `describe`, `import-asset` and `generate` get none.
- **The lock is not trusted at load:** `Policy::dirs` re-validates every `fs.*` item (no `..`, absolute paths or inner `*`) and the sandbox refuses any non-plain relative path before joining it to the root, so a hand-edited `evolve.lock` can't reach outside the project; the load fails naming the plugin, the capability and the item.
- **`fs.*` are preopens at the same relative path**; `true` preopens the project as `.`. A missing granted directory is skipped (no side effects at load); a symlinked one that leaves the project refuses the load; cap-std keeps `..` and inner symlinks inside each preopen.
- **`net`:** refused by `grant` (6.1), dropped by `Policy::new` from a hand-edited lock, and the WASI context disables TCP, UDP and name lookup for gameplay modules and plugins alike. Sockets have two locks on purpose: `allow_tcp(false)`/`allow_udp(false)`, and an explicit deny-all `socket_addr_check` that every bind, connect and send address passes through (wasmtime-wasi 51's default is also deny-all). Either alone keeps the guest off the network, so flipping one of them is an equivalent mutant.
- **Grant coverage became scope-aware** (6.1's `Scope::covers` compared items literally, so the grant line a denial suggests, `api.mutate=entity.spawn`, was refused against a declared `entity.*`).
- **Fuel:** each call gets `per_run` (systems also `per_row` for each matched entity and each delivered signal target), the existing `WasmConfig`; out of fuel is the fixed `OUT_OF_FUEL` message.
- **The engine maps `PluginError::CapabilityDenied` to `ApiError::capability_denied`** (−32020): the test shows the field-for-field mapping; the production `From` belongs to 6.5b's `DynInvoke`, so `concordia-api` doesn't depend on `concordia-evolve-api` in this step.
- **Determinism** reuses the conformance `Rig` at 1 and 8 threads on hello-wasm's system (not the whole `conformance_suite!`, whose `conf.*` types can't be namespaced under a plugin id).
- **By design, against other engines:** Unreal's plugins are trusted native modules with no sandbox, grants or WASM; Godot's GDExtension likewise; Bevy's `Plugin` is compile-time. Sandboxed, capability-scoped WASM plugins are our deliberate difference (ADR-0141).

**Known gaps:** none against the brief. Left to 6.5b: registering a loaded plugin's methods, importers and providers in the engine, and the engine `HostApi` (`Engine::call` + `mutates` from the registry, as the test's `EngineHost`).

#### 6.5b
**Built (2026-12-06):** plugins in the running engine (ADR-0143's lifecycle part).
- **`concordia-evolve`:** `PluginsModule` (`src/engine/`), added by `concordia-app` last when `concordia.toml` has `[plugins]`; the `PluginHost` trait (`kind`, `load`, `reload`) and `LoadedPlugin` (`script_host` for play), which hosts implement: 6.3's `NativeHost` (`src/engine/native.rs`; linked plugins load from the binary, others through the approval gate) and `concordia-script-wasm`'s `WasmPluginHost` (grants from `evolve.lock`), both wired by `Project::plugins_module`; loaded plugins' systems join the next `sim.play` (`start_play_in`, through `concordia_script::schedule_hosts`, which `ScriptsModule` now shares, over `Engine::compiled_templates`, moved from `concordia-scripting`); `register_plugin_methods` registers any host's methods with 6.3's `EngineHost`; `PluginCalls` (a loaded plugin's importer and gen provider bodies), forwarded as an `Importer` (`AssetDb::register`, named `<plugin-id>/<importer>`) and a `ContentProvider` (`ProviderRegistry::with`, `procedural` as declared); `plugin.list`, `plugin.enable`, `plugin.disable`, `plugin.reload` and `plugin.check` (`missing`: a non-loaded plugin's components in the open scene, by plugin, with entity counts; `ToolSize` warns when a method's tool definition is over 2,000 tokens, D5). No method approves, grants or revokes.
- **`concordia-api`:** `EngineModule::started`; `Engine::set_inactive_plugins`/`known_plugins`; the `methods` event topic; `RemoteEngine` mirrors the host's dynamic tier (`transport/mirror.rs`). `component.get` and the write guard treat an inactive plugin's components as opaque.
- **`concordia-scene`:** `ReadOptions::with_inactive`/`is_inactive`, `format_with_options`. **`concordia-cli`:** `concordia fmt` reads with the project's known plugins. **`concordia-assets`:** `AssetDb::unregister`. **`concordia-gen`:** `ProviderRegistry::without`.
- **`concordia-studio`:** `team.toml [plugins."<id>"] roles/skills`, `PluginOffer`, `Roster::load_with`; the hook denies `concordia plugin approve|grant|revoke` for every role and the main session. **`concordia-mcp`:** the role gate adds synced `plugin-*` roles from `policy.json`.
- **Tests:** `cargo nextest run -p concordia-evolve --test native_engine` (6.3's host: `linked_native_plugin_enables_live_and_its_calls_are_the_plugins`, `plugin_systems_run_in_play_and_leave_with_the_plugin`, `reloading_a_linked_native_plugin_is_refused`, `enabling_an_unapproved_native_plugin_is_refused_with_the_approve_line`); `-p concordia-script-wasm --test engine_plugins` (6.4's host, needs `just wasm`); `-p concordia-mcp --test integration -E 'test(/plugin_list_enable_disable_over_mcp|plugin_roles_sync_only_when_listed_and_stay_under_budget/)'`; `cargo nextest run -p concordia-evolve --lib --test engine` (incl. `forwarded_provider_reports_its_declared_version`, `forwarded_provider_returns_its_info`, `plugin_importer_registers_and_imports`, `plugin_gen_provider_runs_and_restores`); `-p concordia-mcp --test integration -E 'test(attached_mcp_sees_plugin_tools_and_list_changed)'`; `-p concordia-app --test integration -E 'test(project_without_plugins_has_no_plugins_module)'`; `-p concordia-cli --test cli_fmt -E 'test(fmt_keeps_opaque_components_byte_identical)'`; `-p concordia-studio --test hook_pre_tool_use --test sync_behavior -E 'test(/agents_cannot_run_plugin|plugin_roles_sync_only_when_listed/)'`; `-p concordia-assets --test sidecar -E 'test(unregistered_importer)'`; `-p concordia-gen --lib -E 'test(without_removes)'`; `-p concordia-api --lib -E 'test(mirror_replaces)'`.

**Decisions:**
- **Determinism with plugins is verified at the 6.8 gate** (the author's order 2026-12-06, to shorten wave 2): 6.5b has no 1/8-thread replay test (`replay_with_plugins_is_identical_at_1_and_8_threads` moves to gate item 6); plugin systems at play get ordinary functional tests.
- **`PluginsModule` lives in `concordia-evolve`,** next to the project model it reads and 6.3's native host; hosts plug in through `PluginHost`, so wasmtime code stays in `concordia-script-wasm` (`WasmPluginHost`, which now depends on `concordia-api`).
- **One method bridge for both hosts:** 6.3's private registration (`EngineHost`, the `PluginError` to `ApiError` mapping with `CapabilityDenied` as −32020) is exposed as `concordia_evolve::register_plugin_methods(methods, desc, Arc<dyn PluginCaller>)`; the WASM host passes its component as a `PluginCaller` and writes no mapping of its own (the lead's no-duplicates order). `EngineHost` gained `HostApi::mutates` (the registry's answer), without which the WASM policy treats every call as mutating and a plugin granted only `api.read` can't read (`wasm_reads_need_only_api_read_through_the_engine`).
- **Linked native plugins can't hot-reload** (`plugin.reload` answers `NotPermitted`: rebuild the binary); a dylib reload outside play migrates an empty world, since `NativeHost::reload` wants one. Native plugins' importers and gen providers aren't forwarded here (`extensions` is `None`): 6.7a's `LinkedPlugin` seam registers the real objects.
- **WASM plugins load without approval,** sandboxed by the grants their lock entry records (none without an entry); the `.wasm` path comes from the manifest's `wasm` module. The backend is created on the first WASM load, with the project's DDC.
- **Plugin script hosts use `HostConfig::default()`** (session seed 0), so plugin processor seeds are fixed per plugin and system; their systems run in plugin id order after the project's scripts (the plugins module is last), each with one `plugins.emit_logs` system.
- **`concordia-api` and `concordia-scene` take `PluginId` from `concordia-evolve-api`,** not `concordia-evolve`, which now depends on `concordia-api` (a cycle otherwise). 6.3 makes the same change.
- **A new `EngineModule::started` hook** loads enabled plugins once the engine is built: loading needs the method registry and other modules' state, which `register_types` and `methods` can't reach.
- **Enable loads first, then writes `enabled = true`** (one undoable `Document` edit through `Engine::write_text`, so it needs an open scene); a failed load writes nothing. Undo and redo reach the module through `documents_changed` on `concordia.toml`, which reconciles the loaded set with the file.
- **A plugin disabled during play (an undone enable) stays loaded until the play world is gone:** reconcile marks it deferred, and the module's `poll` (before the next call) unloads it after `sim.stop`. Its systems and components are in use until then.
- **Inactive plugins:** registered types can't be unregistered, so a disabled or failed plugin is marked inactive (`Engine::set_inactive_plugins`): the next `scene.open` reads its components opaque, and `component.get` and the write guard treat them as opaque too. 6.5a's tests pass unchanged.
- **Enable and disable dirty the open scene,** because the toml edit is in the scene's command log (as after `graph.apply`). This is harmless: saving changes no byte (`saving_after_plugin_enable_or_disable_leaves_the_scene_bytes_unchanged`). The editor's save prompt on that flag is a known UX gap for M7.
- **The importer and gen forwarding lives in `concordia-evolve`** (`src/engine/extend.rs`), which now depends on `concordia-assets` and `concordia-gen`, rather than behind another trait wired by `concordia-app`: one place registers and unregisters them, and its tests share the plugin test rig.
- **Importer names are `<plugin-id>/<importer>`, versions hash the plugin version with the item's** (the brief: the plugin's name and version in the import key). Sidecars keep the name across plugin updates; the version change re-imports. Gen providers keep their declared ids (recipes record them); their version is the one `GenDesc.version` declares, else the plugin's semver major, so `inputs_hash` and `gen.restore` hold across rebuilds (6.7b found the hashed version broke restore). `PluginCalls::generate` returns a `GeneratedFile` (bytes and `info`) so `gen.run` keeps the provider's metadata; WIT world 0.1 returns bytes only, so a WASM provider's info is `{}` until a world minor adds it. `Importer` wants `'static` names, so they are interned once per distinct value.
- **Artifact kinds cross the plugin boundary in snake case** (`texture`, `anim_graph`), mapped to `AssetKind` in `extend.rs`; no new `concordia-assets` API.
- **`plugin.check` reports missing plugins itself** (`missing`) rather than changing `scene.info`'s schema.
- **Tool size is the tool definition's JSON length / 4,** the estimate `role_tool_budget.rs` uses.
- **Attached clients follow a `methods` event topic** (the generation and every dynamic method's `schema.get` description) instead of polling; `RemoteEngine` replaces its dynamic tier only when the set changed, so MCP sends one `tools/list_changed` per real change. The new topic changes the `events.subscribe` schema (snapshot and editor schemas regenerated).
- **Plugin roles** are named `plugin-<id with dots as dashes>-<role>` (a valid `RoleId`), sync only when the plugin is loaded and `team.toml` lists them, name every tool explicitly, and resolve against the base catalog plus the plugin's tools. `concordia mcp` rebuilds its policy from the engine, which has no plugin roles, so it adds the synced `plugin-*` roles from `policy.json` when its source hash matches.
- **The hook's deny rule over-matches on purpose:** any command with the words `plugin` then `approve|grant|revoke` is denied (quoting and separators included), even inside an `echo`; a human runs those.
- Unreal enables plugins per project and needs an editor restart; Godot toggles editor plugins live; Bevy builds its plugin set at startup. We enable live, undoably, with opaque data in between.

#### 6.6b
**Built (2026-12-06):** `concordia plugin new|package`, WASM builds in `concordia plugin build`, and the Studio skill `concordia-write-plugin`.
- **`concordia plugin new <vendor.name> --kind native|wasm [--dir] [--engine]`:** `concordia-evolve`'s `new_plugin(NewPlugin { id, kind, dir, engine })` writes `evolve.toml`, `Cargo.toml`, `src/lib.rs`, `tests/plugin.rs`, `AGENTS.md`, `README.md` and `.gitignore` from `crates/concordia-evolve/templates/plugin/*.tmpl` (embedded with `include_str!`). The plugin has the component `<id>.Counter { count, step }`, the system `<id>.tick` (`PostPhysics`, through the pure `advance`), the mutating method `<last>.spawn { step }` (`entity.spawn` through the host) and three tests. `parse_new_id` refuses a bad id with a valid one to try (`suggest_id`), and an id starting with a digit (no Cargo package name can); a folder that isn't empty is refused, suggesting `--dir`. The default folder is `<project>/plugins/<id>`.
- **`concordia plugin build`** builds every native and WASM module (`build_plugin`, `plan_build(plugin, kind, target)`, `ModuleBuild`, `WASM_TARGET`): WASM is `cargo build -p <crate> --target wasm32-wasip2 --release`, copied to the module path. After a WASM build it prints the `plugin add` line that re-locks it (the content hash covers `build/`).
- **`concordia plugin package <dir> [--out] [--json]`:** `package_plugin(dir)` → `Package { name, bytes, hash, files }`; default output `<dir>/target/package/<id>-<version>.tar`; an `--out` inside the hashed content is refused (`inside_content`).
- **Studio:** the default skill `concordia-write-plugin` (new → test first → edit → `cargo test` → `plugin check` → `build` → `add`, then the hand-off to a human), preloaded by the gameplay programmer, who also gains `plugins/**` and the bash patterns `concordia plugin new|check|build|add|package *`.
- **Tests:** `cargo nextest run -p concordia-cli --test plugin_cli -E 'test(plugin_new_refuses_bad_ids_and_non_empty_dirs) | test(generated_plugin_passes_plugin_check) | test(plugin_package_is_reproducible) | test(plugin_package_excludes_target_and_vcs_dirs) | test(plugin_build_builds_wasm_modules_for_wasm32_wasip2_in_release)'`; the slow `cargo nextest run -p concordia-cli --test plugin_templates` (`plugin_new_native_and_wasm_templates_build_and_pass_their_tests`: both kinds generated, `cargo test`, `plugin build`, approve or re-lock, `plugin check`, in the shared `target/plugin-templates`); `cargo nextest run -p concordia-studio --test sync_snapshots --test skills` (`write_a_plugin_skill_syncs_and_never_approves`); unit tests `-p concordia-evolve --lib -E 'test(/scaffold::|package::|build::/)'`.

- **Mutation review:** 62 hand-written mutants. The predicted gaps got tests (ee4b71e7), and the three survivors got one each: `plugin_build_skips_process_modules`, `build::tests::process_modules_have_no_cargo_build` and `plugin_new_engine_flag_beats_the_environment`. `package-no-deterministic-mode` is equivalent: every entry goes through `append_data` with an explicit header, and `HeaderMode` only affects `append_path`/`append_file`.
- **Gate pins changed on purpose (the role change):** `tests/fixtures/m3-studio-game/studio/agents/gameplay-programmer.md` and the new `studio/skills/concordia-write-plugin/SKILL.md` are recopied from the default roster (`fixture_studio_is_the_default_roster`), and the snapshots `integration__m3_studio_sync__m3_fixture_agents_and_skills.snap` and `integration__m3s_studio_sync__m3s_agents_and_skills.snap` gain only `.claude/skills/concordia-write-plugin/SKILL.md`.

**Decisions:**
- **One template for both kinds, not two copies.** Native and WASM plugins share their source: `export_plugin!(T, "<id>")` serves both, and `RunCtx` is `concordia-evolve-api`'s. Only the manifest's module and capabilities, the crate's `dylib` feature or `wasm` SDK feature, and WASM's empty `WasmPlugin` impl differ, as placeholders. The template isn't derived from hello-native/hello-wasm by code: those are the host tests' fixtures (Greeter, the `v2` build, seeded noise), and bending them into a template would change what 6.3's and 6.4's tests pin. Drift against the SDK is what matters, and `plugin_templates` catches it by building and testing both kinds against the workspace crates. A unit test checks every placeholder is filled for both kinds.
- **The template lives in `concordia-evolve`** (`templates/plugin/`, `.tmpl` files, never workspace members or rustfmt inputs), beside `PluginProject`, following 6.6a's "logic in the library, the CLI parses and prints".
- **Generated plugins depend on the SDK by path** in a Concordia checkout (`--engine`, else `$CONCORDIA_ENGINE_SRC`, else the checkout the binary was built from), written relative when possible. The crates aren't published, and a git dependency would need a revision the binary doesn't know. The plugin's `Cargo.toml` has an empty `[workspace]`, so a game's Cargo workspace doesn't absorb it.
- **The archive is uncompressed ustar from the `tar` crate** (0.4, MIT OR Apache-2.0, `default-features = false`, so no `xattr`). The workspace had no archive crate; `tar` was chosen for `HeaderMode::Deterministic`. Entries are regular files only, in the content hash's sorted order, under `<id>-<version>/`, with mode 0644, uid/gid 0, mtime 0 and no owner names. No compression, because deflate output can change between compressor versions.
- **The package hash is the content hash, from the same bytes:** `hash::ContentHasher` is now the one hashing path (`content_hash` uses it too, and its pinned-hash test still passes), and the archive holds exactly `content_files(dir)`. So `target/` and `.git/` are skipped at any depth, symlinks are refused, and `build/` is included, as `approve` hashes it.
- **WASM builds re-lock rather than approve:** a WASM plugin needs no approval, but its lock hash must match its files, so `build` prints the `plugin add` line (grants are kept).
- **The skill is preloaded by the gameplay programmer,** with only the five non-trust `concordia plugin` commands in its bash allow-list. No MCP tool changes, so the role budget is unchanged (D5). Agents outside a role have no shell in Studio, and the role's explicit allow-list can't match `approve`, `grant` or `revoke` (tested through the generated policy); 6.5b's deny hook is the second guard. The skill names the trust steps only in its "Hand off to a human" section, which says never to run them.
- **Matching other engines:** Unreal's editor makes a plugin from templates (the "New Plugin" wizard: a descriptor, a module and its build file) and packages it ("Package Plugin"); ours does the same from the CLI. The reproducible archive and its approve-equal hash are by design (ADR-0141). Godot has no plugin generator for GDExtension (its godot-cpp template is a separate repository); Bevy plugins are ordinary crates (`cargo new`).

**Known gaps:** none against the brief.

#### 6.7a
**Built (2026-12-06):** the OBJ importer as the first-party plugin `concordia.obj` (D4), the linked-plugin seam for in-process importers and gen providers, and first-party approval.
- **`crates/concordia-plugin-obj`** (the first-party layout, shared with 6.7b's `concordia-plugin-sfx`): `ObjPlugin` registers `ImporterDesc` read from `ObjImporter` itself (`obj`, version 2, `["obj"]`). `linked()` gives the `LinkedPlugin` with a fresh `Arc<ObjImporter>`, and `MANIFEST` is its `evolve.toml` (`include_str!`). It has no importer code, no `cdylib` and no `dylib` feature.
- **`concordia-evolve`:** `LinkedPlugin { plugin, importers, providers }`. `NativeHost::link(id, impl Into<LinkedPlugin>)` still takes a `Box<dyn Plugin>`, and `is_linked` is new. `NativePlugin::importers`/`providers`. `FirstParty` (pinned hashes), `FIRST_PARTY_APPROVER` (`engine:first-party`), `manifest_folder_hash`, `Lockfile::verdict_with`, `approve_first_party`, `ApprovalReason::NotFirstParty`, `LockError::NotFirstParty`, `PluginProject::with_first_party`/`approve_first_party`, `check_project_with`.
- **Over 6.5b's engine side:** `LoadedPlugin::importers`/`providers` (empty by default; `NativePlugin` passes its linked lists through); `extend::add_in_process`/`remove_in_process` register them as they are when a plugin loads and remove them by instance (`Arc::ptr_eq`) when it unloads, restoring any gen provider one shadowed; `PluginsModule::with_first_party`, so `plugin.list`/`plugin.check` accept the engine approval. **`concordia-assets`:** `AssetDb::importers`, `unregister_instance`. **`concordia-gen`:** `ProviderRegistry::without_instance`.
- **`concordia-app`:** `first_party_plugins()` (`FirstPartyPlugin { id, manifest, linked }`), `first_party()`, `enable_first_party(root, at)` and `link_first_party(NativeHost)`, which `Project`'s plugins module uses, so every `[plugins]` project's native host links the first-party plugins. **`concordia-cli`:** `concordia new` (not `--minimal`) runs `enable_first_party`; `plugin list|check|approve…` open projects with the first-party set.
- **Tests:** `cargo nextest run -p concordia-plugin-obj --test plugin` (`obj_plugin_is_statically_linked_and_needs_no_dylib`, `each_link_is_its_own_importer_instance`, `manifest_is_the_crates_evolve_toml_and_matches_registration`); `cargo nextest run -p concordia-evolve --test first_party` (`engine_approval_is_refused_for_non_first_party_ids`, `first_party_approval_is_recorded_as_the_engine`, `engine_approval_needs_the_pinned_hash`, `an_engine_approval_never_covers_a_library`, `humans_cannot_write_the_engine_approver`, `other_engine_actors_do_not_parse_as_approvers`, `pinned_hash_is_the_manifest_alone_folder_hash`); `cargo nextest run -p concordia-cli --test cli_new -E 'test(/obj_plugin|first_party/)'` (`concordia_new_enables_the_obj_plugin_with_a_pinned_hash`, `concordia_new_records_first_party_approval_as_engine`); `cargo nextest run -p concordia-app --test integration -E 'test(/^obj_plugin::/)'` (`project_without_plugins_imports_obj_as_before`, `obj_import_suite_passes_unchanged_with_the_obj_plugin_enabled`, `disabling_obj_plugin_falls_back_to_or_removes_the_importer`); `cargo nextest run -p concordia-evolve --test native_engine -E 'test(linked_importers_and_providers_register_first_and_leave_by_instance)'`; `-p concordia-evolve --test native_host -E 'test(linked_plugins_hand_over_their_providers_and_importers)'`; `-p concordia-evolve --test native_engine -E 'test(/a_disabled_plugins_provider_never_comes_back|a_provider_already_registered_is_not_recorded_as_shadowed|the_plugins_module_accepts_engine_approvals_only_for_its_first_party_set/)'`; `-p concordia-evolve --test engine -E 'test(reload_swaps_in_process_importers_without_duplicates)'`; `-p concordia-assets --test sidecar -E 'test(unregistering_an_instance_leaves_the_importer_it_shadowed)'`; `-p concordia-gen --lib -E 'test(without_instance_removes_only_that_provider)'`.

**Decisions:**
- **In-process seams are for linked plugins only.** A linked plugin hands the engine real `Importer`/`ContentProvider` objects (`LinkedPlugin`), which `extend::add` registers as they are. Dylib and WASM plugins keep 6.5b's `PluginCalls` forwarding. Why: `ObjImporter` needs `ImportInput`'s `read_relative` (`.mtl`, textures), `sub_ids`, `jobs` and `derived` and returns `uv_provenance`, none of which crosses a bytes-only ABI, so forwarding would change its output. Linked code shares the binary's types, and a dylib or a WASM guest does not.
- **The plugin's importer keeps its own name and version** (`obj`, 2), not 6.5b's `<id>/<importer>` with a hashed version. So sidecars (`importer: "obj"`), import keys and provenance (ADR-0122) are byte-identical with or without the plugin, and toggling it re-imports nothing. Provenance records `obj` either way. The plugin supplies the same code, so a different name would claim a difference there isn't.
- **The built-in yields by order, not by removal.** `model_importers()` keeps `ObjImporter` for every project (gate item 7). An enabled plugin's importer is registered first (`AssetDb::register` inserts at the front and the first match wins), and disabling removes only that instance (`Arc::ptr_eq`, not by name, which would also remove the built-in). So there is no duplicate-registration error and no double import, and disable falls back to the built-in. This matches Unreal, where turning off a plugin removes its features, as far as the plugin goes, but the engine's own importer stays so projects without `[plugins]` behave as before.
- **`concordia new` writes the plugin's own manifest to `plugins/concordia.obj/`** and adds it with 6.6a's `PluginProject::add` (a path source), so no new source kind was needed and `list`/`check`/6.5b's loader read it like any plugin. The lock pins that folder's content hash (`manifest_folder_hash` of the embedded manifest): the same in every project from one engine build, so it can't move (D4).
- **The approval is `engine:first-party`, not `human:<user>`** (the lead's decision). An agent may run `concordia new` through its harness, so a human actor would be untruthful, and the trust comes from the engine binary that links the code (6.3's static-link rule). It counts only for ids in `first_party_plugins()` at their pinned hash (`verdict_with`). Plain `verdict` and `library_verdict` never accept it, an engine approval with a `library_hash` doesn't parse, and `approve` (CLI) still writes `human:*` only. An edited folder or a hand-edited lock naming another id is therefore unapproved (ADR-0141, "First-party plugins").
- **A shadowed gen provider comes back.** `ProviderRegistry::with` replaces a provider with the same id, so `add_in_process` keeps what it replaced and `remove_in_process` restores it unless another provider took the id since. Importers need no such record, because the database keeps every one.
- **A disabled plugin's provider never comes back.** When a plugin unloads, every other loaded plugin's shadow list swaps the unloaded plugin's providers for what that plugin had shadowed (`InProcess::inherit`). So with A and B both serving `sfx`, disabling A and then B restores the built-in, not A's provider (`a_disabled_plugins_provider_never_comes_back`). The 6.7b Sfx plugin is this case.
- **Only with `[assets]` on** (`concordia new` without `--minimal`): an OBJ importer has nothing to do without the assets module.
- **The catalogue lives in `concordia-app`** (the composition root that already lists `model_importers()`), not in `concordia-evolve`, which plugin crates depend on (a cycle otherwise).
- **Other engines:** Unreal ships OBJ import as an engine plugin (Interchange) enabled by default in new projects, which this matches. Godot's OBJ import is built in, with no plugin; Bevy's `bevy_obj` is a third-party `Plugin` added at compile time, which is our static link.

**Known gaps:** none against the brief. **Deliberate snapshot changes:** none moved. Every `concordia new` project now has `[plugins]`, `plugins/concordia.obj/evolve.toml` and `evolve.lock`, and with 6.5b its plugins module, so `plugin.*` is in its method list. Even so, no pinned snapshot or tool list moved, and the tool budgets passed unchanged (`role_tool_budget`, `agent_surface`, `approve_is_refused_over_mcp`, the mcp `tools::`/`plugin_` tests, m3*/m3s* and m15_uvs).

#### 6.7b
**Built (2026-12-06):** the `process` module kind (out-of-process gen providers, approved like native modules) and the Sfx provider as the first-party `concordia.sfx` plugin.
- **`concordia-evolve`:**
  - `ModuleDecl.process: Option<ProcessDecl { launcher, args, timeout_s, generator: GenDecl { id, kind, extensions } }>`. The fields are process-only and refused on other kinds; `gen` in TOML.
  - `process_providers(&PluginDir, &Lockfile)` runs the native approval gate, then maps each module to `concordia_gen::PluginProvider`.
  - `plugin list` and `plugin check` count process modules as needing approval.
  - `ProcessHost` (`src/engine/process.rs`), the `PluginHost` for `process` modules, added by `Project::plugins_module`. Its providers reach `gen` through 6.5b's `PluginCalls` forwarding (`GeneratedFile` carries the runner's `info`; the version is the plugin's semver major). Every run re-checks the approval, and `plugin.reload` re-approves and swaps the commands.
- **`concordia-gen`:** `PluginProvider::owned_by(plugin)`, so errors name the plugin. `GenConfig::legacy_hint`, which `GenModule::new` logs once.
- **`crates/concordia-plugin-sfx`:** `SfxPlugin` registers a `GenDesc` read from `SfxProvider`. `MANIFEST` is its `evolve.toml`; `export_plugin!(SfxPlugin, "concordia.sfx")`; `linked()` hands the engine `SfxProvider` itself through 6.7a's `LinkedPlugin.providers`. `concordia-app`'s `first_party_plugins()` lists it after `concordia.obj`, so `concordia new` enables it with an `engine:first-party` approval at its pinned hash and the plugins module registers it in-process (`add_in_process`). Built on 6.7a's branch by the lead's one-time exception to the no-stacking rule.
- **Tests:**
  - `cargo nextest run -p concordia-evolve --test process --test manifest -p concordia-gen --test plugin`: `process_module_runs_through_the_gen_plugin_runner`, `process_module_failure_is_reported_with_the_plugin_id`, `unapproved_process_module_is_not_run`, `changed_process_executable_needs_reapproval`, `process_module_lock_row_roundtrips`, `process_module_declares_its_launcher_and_gen_provider`, `process_module_fields_are_validated` and `legacy_gen_plugin_entries_still_work_and_hint_at_evolve`. They need `python3`.
  - `cargo nextest run -p concordia-cli --test plugin_cli -E 'test(process_plugins_need_approval_like_native_ones) | test(check_refuses_a_plugin_mixing_module_kinds)'`.
  - `cargo nextest run -p concordia-plugin-sfx`.
  - `cargo nextest run -p concordia-cli --test cli_new -E 'test(concordia_new_enables_sfx_with_a_pinned_hash)'`.
  - `cargo nextest run -p concordia-app --test integration -E 'test(/sfx_plugin::/)'`: `sfx_suite_passes_unchanged_with_the_sfx_plugin_enabled` (every preset at two seeds plus a tuned jump: bytes, `info` and provenance equal the project without plugins, on and after `plugin.disable`), `mixed_kind_plugin_is_refused_not_partly_loaded`, `project_without_plugins_generates_sfx_byte_identically` (pins the pre-M6 BLAKE3 of an explosion at seed 3, provenance version 1 and no plugins module), `enabled_process_plugin_serves_gen_run`, `unapproved_process_plugin_is_not_loaded_in_the_engine` and `process_script_changed_after_load_is_refused_until_reapproved`. They need `python3`.

**Decisions:**
- **One runner.** A process module is mapped onto `concordia-gen`'s existing `[[gen.plugin]]` runner (`PluginConfig` → `PluginProvider`, `process::run`). The command is `launcher… <plugin dir>/<path> args…`. Why: the brief forbids a second runner, and the protocol (JSON on stdin, a file at `out`, `info` on stdout, process-group kill on timeout) is already tested.
- **Process plugins reach the engine through 6.5b's seam:** `ProcessHost` is a `PluginHost`, and its `LoadedPlugin::extensions` is a `PluginCalls`. That wraps the runner with the project root (for `GenContext`) and returns `GeneratedFile { bytes, info }`. Why: no second registration path. The provider version is the plugin's semver major (`GenDesc.version: None`), so it moves only with a breaking plugin release.
- **A plugin whose modules need more than one host fails closed** (the lead's decision). `plugin.enable` (the engine's load, `host_for`) and `plugin check` refuse it with an error naming the plugin and its kinds, plus the fix: "split it into one plugin per kind". Before, 6.5b loaded it through its first module's host and silently ignored the rest. `PluginManifest::mixed_kinds` is the one definition both use. Why: a partly loaded plugin looks enabled but lacks modules. 6.6b's `plugin build` test (WASM plus process) only builds, so it is unaffected. Loading each module through its own host is M7's.
- **The approval is re-checked on every run, not only at load.** Why: the process runs whatever is on disk at that moment, unlike a native library, which is copied at load. Hashing the plugin folder per `gen.run` is cheap next to starting a process.
- **A process plugin's reload may not change its providers** (`NotPermitted`: disable and enable it). Why: 6.5b registers providers at load. A reload swaps the approved commands behind the same ids.
- **Process modules need human approval (D3, the lead's decision).** A process runs code with the user's privileges, and a git plugin could ship any executable. The native gate (`require_approval`) runs first, and the refusal is the native one (`NotPermitted` plus `concordia plugin approve <id>`). The lock records the module row (`launcher`, `args`, `timeout_s`, `gen`; omitted when empty, so native and WASM rows are unchanged) plus the usual `hash` and `approved`. There is no separate executable hash: the module path may not lie in `target/` or `.git/` (refused at parse), so the content hash always covers it. A system `launcher` (`python3`) is trusted as the user's own tool and isn't hashed. ADR-0141, "Process modules".
- **Legacy `[[gen.plugin]]` stays unapproved and unchanged.** Why: the user wrote the command into their own `concordia.toml`, which is the trust decision. It logs one `tracing::warn` line from `GenModule::new` pointing at `[[module]] kind = "process"`.
- **`gen` is required on a process module in M6.** A process module is a gen provider here, and one without `gen` would run nothing silently. It is refused at parse with the `gen = { id, kind, extensions }` line to add. `ProcessDecl.generator` is a `GenDecl`, not an `Option`. The 6.1 test manifest's bare process module gained a `gen` table deliberately for this. A later non-gen use would add its own field.
- **`gen` is validated by `Registrar::gen_provider`** (one definition of the id, kind and extension rules). The kind is mapped to `GenKind` when providers are built, with an error naming the plugin, because the manifest model has no `GenKind`.
- **Errors name the plugin:** `plugin <id> (gen provider <provider>) exited with <code>: <stderr tail>`. Legacy messages keep `plugin <provider>`.
- **Sfx runs in-process through 6.7a's `LinkedPlugin.providers`, not `PluginCalls`.** Why: through `PluginCalls` the provider version became a hash of the plugin version, and `info` was lost. That breaks `gen.restore` of earlier files and the suite's `info.frames` check. The plugin hands the engine `SfxProvider` itself, so bytes, `info`, seed, procedural flag, version and provenance are the built-in's.
- **The descriptor is read from `SfxProvider`** (id, kind, extensions, schema, procedural), so the two can't drift.
- **Matching other engines:** Unreal has no out-of-process plugin module type, so a process module is closest to an Unreal Program module that the editor runs (by design). Godot and Bevy have no equivalent.

- Mutant-sweep tests (one per real survivor at 7fb446f3): `non_process_modules_refuse_each_process_field`, `process_module_refuses_an_empty_arg`, `modules_of_one_kind_are_not_mixed` (`-p concordia-evolve --test manifest`); `check_accepts_two_modules_of_one_kind` (`plugin_cli`); `plugin_timeout_defaults_to_five_minutes` (`-p concordia-gen --test plugin`; the default is now `PluginConfig::DEFAULT_TIMEOUT_S` and `PluginConfig::timeout()`); `reloaded_process_plugin_runs_its_new_script`, `reload_that_changes_the_gen_providers_is_refused`, `each_process_module_runs_its_own_command` (app `sfx_plugin::`).

**Deliberate changes:** 6.6b's two process-module build fixtures (`concordia-evolve` `build::tests::process_modules_have_no_cargo_build` and `plugin_cli::plugin_build_skips_process_modules`) now declare a `gen` table, because 6.7b makes `gen` required on process modules; their assertions are unchanged. Every `concordia new` project also gets `plugins/concordia.sfx/evolve.toml`, its `[plugins]` entry and its lock row next to `concordia.obj`'s; no pinned snapshot moved.

**Known gaps:** a plugin whose modules need more than one host is refused, not partly loaded. Loading each module through its own host is an M7 item (the lead records it).

#### 6.8 gate
**Built (2026-12-06):** `tests/gates/m6_evolve.rs`, the amended gate over the shipped binaries: a human runs `concordia plugin …` (with an isolated git identity, `human:gate-human`) and an agent drives `concordia-mcp` over stdio (`--actor agent:m6-gate`, `--deterministic-ids`, `--threads`), with no API key, on a temporary project holding copies of `examples/plugins/hello-native` (`just native-fixtures`' library) and `hello-wasm` (`just wasm`'s component).
- **Items:** 1 `m6_add_approve_grant`, 2 `m6_enable_live_over_mcp`, 3 `m6_denied_capability`, 4 `m6_native_hot_reload`, 5 `m6_disable_keeps_scene`, 6 `m6_replay_deterministic`, 7 `m6_no_plugins_unchanged`, 8 `m6_tampered_native_refused`, `m6_tampered_process_module_refused`, `m6_forged_first_party_approval_refused`, 9 `m6_first_party_plugins`.
- **Item 6, the determinism check deferred from 6.4 and 6.5b:** both plugins' systems run in a 240-tick session recorded at 1 and at 8 threads. The two recordings' per-tick world hashes and checkpoints are identical, each replays at the other thread count with no divergence and the same final hash, and the systems demonstrably ran. A difference names the first differing tick. No bug was found.
- **Item 7's pins** (`tests/fixtures/m6/pre-m6-pins.json`): `initialize`, the 35 core tools of a project without `[plugins]`, its `schema_get` index and all 37 example scenes' canonical text, captured by the ignored `m6_capture_pre_m6_pins` from `concordia-mcp` built at b92b5296 in a scratch worktree (since removed), each scene opened in its own example project with its script modules installed from the shared fixtures. `support/m6_pins.rs` applies M6's deliberate changes to the pins by name; there is one: 6.2a's `plugin` actor kind in every actor `pattern` and its doc line (#422). Nothing else differs.
- **`just gate-tests M6`'s `m6)` arm** adds the crate tests that are gate items: 6.4's grant, fs-scope, `net` and 1/8-thread determinism tests; 6.3's approval, tamper, library-hash and bytes-loaded tests and its systems' 1/8-thread hashes; 6.5a's opaque round trip; 6.6b's reproducible package; 6.7b's unapproved and changed process-module tests.
- **`gate-live M6`** (`tools/gates/m6_live.sh`, `m6_live_prompt.md`, the checker `m6_live_plugin.rs`): Claude Code on a subscription writes `acme.dice` from `concordia plugin new --kind wasm`, adds a read-only `dice.double` that logs through the host, tests, checks, builds and adds it, enables it with `plugin_enable` and calls `dice_double` with a random number from the prompt. The checker asserts the lock, a fresh engine's answer, the plugin's own log line for that number in the served engine's log, the reported result and no API key. Defined, never run by the team.
- **Docs:** the plugins guide's final pass (kinds and trust, the engine comparison), the agent guide's `plugin_*` tools and refusals, `tests/gates/README.md`, ADR-0140–0144 Accepted with a "Verified at the M6 gate" section each.
- **Tests:** `cargo nextest run -p concordia-tests --test integration -E 'test(/^m6_/)'` on Vulkan strict, after `just wasm`, `just native-fixtures` and a build of `--workspace --tests --bin concordia-mcp --bin concordia`.

**Decisions:**
- **The agent is a plain `concordia-mcp` client with Studio off** (as M3's replay gate), not the Studio hook path the M15 gate uses: no default role holds `plugin_enable` or a plugin's tools (D5), so a role session can't reach them.
- **`McpClient` counts `notifications/tools/list_changed`** (`tools_changed_count`, `tools_changed_after`) and exposes the `initialize` result, rather than a second client.
- **`plugin add` enables by default,** so the gate marks entries `enabled = false` in `concordia.toml` after adding (as a human edits it) and the agent enables them live.
- **Item 4 steps the simulation with `sim.step` only:** `sim.play` runs in real time, so ticks pass during the approve and reload (the first run read 40 for an expected 3; not a bug).
- **Item 8 tampers by adding a line** to the library and to `src/lib.rs`: flipping a byte of the source made the hidden-state source check refuse it first, which tests a different gate.
- **Item 7 captures from a b92b5296 build, not from snapshot files:** no pre-M6 snapshot holds the whole `tools/list` or schema index. Scenes are pinned by BLAKE3 and length (their files didn't change in M6); tools and the index in full, so each deliberate change is applied to the pins as a named transform with its PR, and a failure lists every leaf that differs.
- **The live gate proves the MCP call through the plugin's own log line** (`concordia::plugin`, actor `plugin:acme.dice`) for a number only the prompt holds: the engine logs no method calls, and the agent can't grant `api.mutate` for the template's `spawn`, so the method it adds needs no capability.
- **A 60 s × 10 nextest limit for `m6_evolve::`,** like the other MCP gates: the first tests wait for `bins.rs`' nested `cargo build`.
- **Item 9 lines up asset ids by copying the plugged project's sidecars** into the built-in project before it imports (an existing sidecar keeps its id), as 6.7a's test does: the asset database's ids are random even with `--deterministic-ids`.
- **Build first, test at the end (the author's order, 2026-12-06).** Item 9 and item 8's process and forged first-party tests were written against #433 and #434 with no red run, and passed in the one final run with the whole gate (67 tests).

**Known gaps (for M7):** `tests/src/bins.rs`' nested `cargo build` holds the first gate tests for about 4 minutes even on a warm tree (it also rebuilt under a running suite when a gate file changed). The WASM gen provider's `info` is `{}` until a world minor adds it (6.5b). Neither gate item is affected.

#### Close-out (lead, 2026-12-06)
- **Steps:** 6.0 refinement (#420), spikes S1 and S2 (their As built and ADR updates in #425), 6.1 #421, 6.2a #422, 6.2b #428, 6.3 #431, 6.4 #430, 6.5a #429, 6.5b #436, 6.6a #427, 6.6b #437, 6.7a #433, 6.7b #434, 6.8 #443; wave docs #425, #432. One PR each, against main, squash-merged.
- **Mutants:** 743 hand-made mutants over 6.1–6.7b (`target/pending-mutants/M6.json`), run on every step before its merge: all killed, failed to compile, or argued equivalent in the step's entry or in `target/m6/equivalent-mutants.md`. 6.8 adds only gate tests, pins and docs, so it has no mutants of its own.
- **Real bugs the mutants and gap tests found before merge:**
  - a native plugin hashed before it was copied (6.3: now copy, then hash the copy, then load it, with `library_hash` in the lock);
  - WASM filesystem grants not re-validated at load (6.4);
  - a disabled plugin's importer or provider not restored to the built-in one (6.7a);
  - unload deferred past play never applied (6.5b);
  - a process module without `gen` loading with no providers (6.7b: now refused).
- **Gate:** `just gate-tests M6` 27 of 27 on main d74eab61 (Linux, Vulkan, strict validation): `m6_evolve` items 1–9 plus the crate tests in the recipe's `m6)` arm. Determinism (item 6) gives identical per-tick hashes at 1 and 8 threads; with no plugins, `tools/list`, all 37 example scenes and the schema index match the pins taken at b92b5296. The one deliberate difference is 6.2a's `plugin` actor kind. `gate-live M6` is defined and left to the author.
- **The author's decisions during M6 (2026-12-06):**
  1. **Test order:** for the rest of M6, build first and run the tests once at the end, instead of a red run per test; tests were still written, never weakened, and green before merge. CLAUDE.md's TDD rule is unchanged.
  2. **`just check full` was skipped** for M6; `just gate-tests M6` and every step's scoped suites, clippy and fmt ran instead.
  3. **6.7b was built on 6.7a's branch** (a one-time exception); the two PRs still merged separately, 6.7a first.
  4. **Mutants for 6.7b and 6.8 were limited to their new code;** survivors were sent back once, after all the wiring, and determinism was checked once, at the gate.
  5. **The local build gate runs 2 jobs at a time** (was 4): on this 24-thread box, 4 parallel test runs queued the CPU to a load above 100, and the timeouts this caused cost more than the parallelism saved.
- **ADRs:** 0140–0144 accepted.
- **Known gaps → M7 7.0p:** the gate binaries' nested build stall; a WASM gen provider's empty `info`; plugins mixing module kinds refused rather than loaded per host; enable/disable marking the scene unsaved.
- **Pre-release list:** `just gate-tests M6` on the M3 Pro (native plugins as `.dylib`s through copy-on-load and approval, and item 6's 1/8-thread hashes on ARM).
- **Code review (2026-12-06):** a scoped security and correctness review of M6's diff, plus a light pass over M15 and M16. 8 findings fixed before M7 (#445 human-only, #446 api, #447 opaque, #448 trust; the sections below); 22, plus 2 follow-ups found while fixing, go to M7 phase 7.0q; 38 were investigated and ruled out.

#### Review fix: api
- **Findings fixed:** S4 (`api.read` was not read-only) and S5 (a plugin's edits inside the caller's open transaction were journaled as the caller), from the M6 security review.
- **Tests:** `concordia-script-wasm --test engine_plugins`: `api_read_cannot_save_a_scene`, `api_read_cannot_open_a_scene_or_a_session`, `api_read_still_runs_pure_queries`, `plugin_edits_inside_the_callers_txn_are_journaled_as_the_plugin`, `plugin_edits_outside_a_txn_are_their_own_plugin_commit`; `concordia-command --test journal`: `another_actors_op_inside_a_txn_keeps_its_actor_through_the_journal`.
- **Deliberate behaviour changes:**
  - `api.read` now covers only methods marked `Method::PURE`. The core pure queries are `component.get`, `entity.get`, `entity.templates`, `log.tail`, `query.run`, `scene.info`, `scene.text`, `schema.get`, `terra.inspect`, `terra.stats` and `txn.history`. Every other method, including module methods not yet audited and every plugin (dynamic) method, needs `api.mutate`.
  - Inside a held transaction, an op by an actor other than the transaction's author records that actor (`AppliedOp::actor`, omitted otherwise, so journals without plugins are byte-identical).
- **Decisions:**
  1. **`PURE` is a separate, opt-in attribute beside `MUTATES`** (`Method::PURE`, `MethodInfo::pure`, `AnyMethod::pure`), checked at compile time to never be set on a mutating method. Why: `MUTATES` means "needs an actor and is journaled", which is a different question from "has no effect at all"; an opt-in flag fails closed for new methods.
  2. **Plugin (dynamic) methods are never pure.** Why: a plugin declares its own `mutates` (S7), so its word can't widen another plugin's `api.read`.
  3. **Module methods are not marked in this fix**; only the core (`concordia-api`) methods were audited. Plugins calling a module query such as `asset.list` or `render.stats` now need `api.mutate` until a module marks it `PURE` (fail-closed; follow-up).
  4. **`resource.read` stays not pure:** it runs module-provided readers, and it is editor plumbing a plugin doesn't need.
  5. **Per-op actor rather than a nested transaction** for S5: the simplest change that keeps undo grouping exactly as it was (one transaction, one undo step) while the journal attributes each op. `txn.history` still lists the transaction under its holder, who controls its commit and undo.

#### Review fix: opaque
- **Findings fixed:** C1 and C2 of the M6 code review (`target/m6-review/correctness.md`). Root cause: a plugin's types stay registered after a live disable, but the opaque paths assumed an opaque component's type was unregistered.
- **C1:** `EditOp::Opaque` now refuses a value only when the entity holds that component typed (was: whenever the type is registered). `entity.duplicate`, `prefab.instantiate` and `entity.despawn`'s undo work after a live disable and a reopen.
- **C2, rule (a), enable is live:** `Engine::set_inactive_plugins` (called on every enable, disable and reconcile) turns the open scene's opaque values of loaded plugins into typed components with `concordia_scene::rehydrate_opaque`, which reads each value through the reader's own validation (`OpaqueComponent::to_typed`). Not journaled, like a scene load; the history is linear, so anything recorded while opaque is only undone after the enable is. A value that doesn't fit the loaded type stays opaque: `component.get` shows any opaque value whatever the plugin's state, `component.add`/`set` on it are refused (`NotPermitted`, fix the file and reopen), and it is logged.
- **Save never panics:** the writer's `debug_assert!` on a name both typed and opaque is now `SceneError::InvalidOpaque`.
- **Tests:** `concordia-evolve --test opaque` (new; 5 tests through the Engine API on the 6.5b rig: duplicate and despawn-undo, prefab instantiate, re-enable, undo across a re-enable, a value that doesn't fit); `concordia-scene --test opaque`: `a_component_both_typed_and_opaque_is_a_write_error`, `opaque_values_of_an_active_plugin_become_typed_in_the_world`, `an_opaque_value_that_does_not_fit_its_type_stays_opaque`. The test host's `.greet` importer now imports a prefab's text as a prefab.
- **Deliberately changed tests:** `concordia-command` `opaque_op_is_refused_for_a_missing_entity_or_a_registered_component` → `..._or_a_component_it_holds_typed` (a registered type the entity lacks is now accepted, and asserted); gate item 5 `m6_disable_keeps_scene` now duplicates, despawns and undoes in the opaque state, then re-enables both plugins and checks the final save is byte for byte (then disables them again for the fresh-server part).
- **ADR-0142** records the rule; the plugins guide's missing-plugins paragraph says enable is live.

#### Review fix: trust
- **Findings fixed:** S1 (grants moved onto different code), S3 (`fs.*` grants over trust files), C3+S6 (a forwarded gen provider or importer taking over an existing id, and disable deleting it). From `target/m6-review/`.
- **S1, grants are tied to content.** `Lockfile::upsert` keeps grants only when the source and content hash are unchanged and returns what it dropped; `concordia plugin add` prints `grants dropped` with the lines that grant them again. `PluginProject::grant` re-locks changed content first (`GrantReport`), so a human re-grant works. The WASM host hashes the plugin folder (the one `content_hash`) at every load and reload and applies grants only through `Policy::for_content`, which needs the locked hash.
- **S3, trust paths are never grantable.** `TRUST_PATHS` = `evolve.lock`, `concordia.toml`, `plugins`, `.git`, `.claude`, `.concordia`, `.cargo`, matched case-insensitively. `Capability::check_trust` refuses `fs.*` = `true` (the project root) and any folder that is or lies inside one: at `grant`, again in `Policy::dirs` at load (a hand-edited lock refuses the load), in the sandbox for a granted folder that resolves there through a symlink, and as a `plugin check` error.
- **C3+S6, extension ids are owned.** `extend::check_clashes` runs before anything of a plugin is registered, on enable and reload: a forwarded (WASM, process) gen provider id already in `gen`'s registry, or a forwarded importer for an extension a registered importer reads, is `NotPermitted`, naming both owners (`the engine` or `plugin <id>`), as D5 does for methods. A linked plugin's in-process provider or importer may not take over what a forwarded plugin serves, but 6.7a's first-party plugins still replace built-ins through `InProcess`.
- **Tests (exploit first):** `plugin_cli.rs`: `re_adding_a_plugin_with_new_content_drops_its_grants`, `granting_after_a_content_change_relocks_the_current_hash`, `fs_grants_over_trust_paths_are_refused`. `engine_plugins.rs`: `changing_a_granted_wasm_plugins_files_denies_its_grants_until_regranted`, `a_hand_edited_fs_grant_over_trust_paths_cannot_write_evolve_lock`. `engine.rs`: `a_forwarded_provider_cannot_take_a_built_in_id`, `a_second_plugin_reusing_a_first_plugins_provider_id_is_refused`, `a_forwarded_importer_cannot_shadow_a_registered_extension`. Units: `policy::tests::{dirs_refuse_a_hand_edited_trust_path, grants_apply_only_to_the_locked_content}`, `sandbox::tests::{the_whole_project_is_never_preopened, a_granted_dir_linking_to_a_trust_path_is_refused}`, `plugin.rs::whole_project_and_trust_path_fs_grants_refuse_to_load`. Red: 15 of 16 failed on the bug (the probe wrote `evolve.lock`); the 16th is a deliberately changed existing test.
- **Deliberate behaviour changes (tests changed):** `lock.rs::lockfile_mismatch_requires_reapproval` (a changed hash now drops grants), `policy::tests::dirs_revalidate_a_hand_edited_lock` (`fs.write = true` is refused, not the whole project), `sandbox::tests::the_whole_project_is_preopened_as_dot` → `the_whole_project_is_never_preopened`, `plugin.rs::whole_project_fs_grants_preopen_the_project_as_dot` → `whole_project_and_trust_path_fs_grants_refuse_to_load`, `engine_plugins.rs::wasm_reload_swaps_in_the_new_build_and_its_methods` (re-grants the new build before calling a granted method). `PluginProject::grant` returns `GrantReport`; `AddReport` gains `grants_dropped`.
- **Decisions:**
  - A WASM plugin whose content changed **loads with no grants** rather than being refused: fail-closed, and the agent sees −32020 with the exact `grant` line rather than a load error; a human re-grant (which re-locks) restores them.
  - `.cargo` is a trust path too (a cargo config can set a build runner); `studio/` is not, since nothing in it runs code by itself.
  - Folders *inside* a trust path (`.git/hooks`, `plugins/x`) are refused, not only ones containing it, since writing any of them runs code or changes a plugin's hash.
  - The in-process (linked) path keeps 6.7a's shadow-and-restore for built-ins and between linked plugins; only clashes with forwarded plugins are refused there. Forwarded removal stays by id, which is now safe because a forwarded id is never shared.
  - `approve` re-locks through the same `relock_current` as `grant`, so approving changed content also drops its grants (it prints nothing new).

#### Review fix: human-only
- **Finding fixed:** S2 (security review): the human-only boundary for `concordia plugin approve|grant|revoke` could be bypassed from an agent's shell (quoting, escapes, `$(…)`, variables, `sh` pipes, `;` after an allowlisted command), and nothing protected `evolve.lock` from a direct write. Design approved by the author on 2026-12-06.
- **What changed:**
  - **The CLI asks a human:** `approve`, `grant` and `revoke` need stdin and stderr to be terminals. They show the id, source, content hash (and approver and library hash, or the capability and resulting scope), and save only once the human types the plugin id. Without a terminal they exit 1, change nothing, and say "run this yourself in a terminal" (`concordia-cli/src/cmd/confirm.rs`).
  - **Test stand-in:** `CONCORDIA_HUMAN_CONFIRM` is accepted only when it equals the 64-hex random secret in the project's `.concordia/human-confirm.secret`, which only `concordia_evolve::confirm_for_tests` writes (`src/confirm.rs`). A wrong value, or a missing or malformed file, refuses.
  - **Path gate:** the default `team.toml` gate adds `evolve.lock` and `.concordia/human-confirm.secret` (beside `concordia.toml`), for the file tools (hook) and path-taking engine methods (`concordia mcp`), both through `Policy::write`. `plugin.enable`/`disable` are unaffected.
  - **Hook:** `human_only_plugin_verb` removes quotes and backslashes before looking for the verb. A new check, `disguises_concordia_plugin`, denies a command that runs `concordia … plugin` with shell specials, or that mentions `concordia` with `$`/backquote expansion or a shell word (`sh -c`, `| sh`).
  - **Allowlists:** `command_matches` never matches a command with `;`, `&`, `|`, a backquote, `$(`, `>`, `<` or a newline, for every role and pattern.
- **Tests (exploit first):** `hook_pre_tool_use.rs`: `shell_spellings_of_human_only_plugin_verbs_are_denied`, `role_allowlists_refuse_shell_metacharacters`, `legitimate_commands_that_mention_plugin_stay_allowed`, `agent_writes_to_trust_files_are_denied`. `plugin_cli.rs`: `human_only_verbs_without_a_terminal_are_refused_and_change_nothing`, `the_test_confirmation_with_a_wrong_or_missing_secret_is_refused`. `confirm::tests::a_created_secret_confirms_and_nothing_else_does`, and a `cli_new` assertion that a new project has no secret. Red: 5 of 7 failed for the bug (the two passing are the legitimate-commands guard and the `cli_new` assertion, both true before the fix too).
- **Deliberate behaviour changes:**
  - The CLI tests (`plugin_cli.rs` `Fixture::cli_as`, `plugin_templates.rs` `plugin`) and the M6 gate (`m6_evolve.rs` `Gate::cli`) confirm through `confirm_for_tests`, because the verbs now need a human.
  - Role allowlist patterns (`*` included) no longer match chained, piped or redirected commands, such as `cargo test * 2>&1 | tail`.
  - Agents can no longer edit `evolve.lock` through Studio's file tools.
- **Decisions:**
  - **The stand-in is an env var plus a path-gated file, not a feature flag,** because the gate runs the shipped binary. The env var alone does nothing, and no real project has the file.
  - **A set but wrong stand-in refuses,** with no fallback to the terminal prompt, so a misconfigured test can't hang waiting for input.
  - **Confirmation comes after the change is computed in memory and before it is saved,** so the human sees the exact hash being approved, including any re-lock.
  - **The metacharacter refusal applies to every allowlist pattern, not only `concordia plugin …`,** because `cargo test *` carried the same `;` hole.
  - **The hook rule is scoped to commands that run `concordia … plugin`** (the lead's narrowing), so `cargo nextest -p concordia-plugin-sfx -E 'test(x)'` and `git log --grep 'plugin'` still run.
  - **The limit is stated in ADR-0141:** an unrestricted shell or a `build.rs` can fake a terminal or write the secret, so Claude Code `permissions.deny` rules (snippet in the plugins guide) are the backstop.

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
