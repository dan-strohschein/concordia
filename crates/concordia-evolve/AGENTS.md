# concordia-evolve: agent guide

## Purpose
Evolve's pure plugin model (M6 6.1): parse and validate `evolve.toml` and `concordia.toml [plugins]`, resolve plugins (engine and Evolve API ranges, dependency versions, load order), read and write `evolve.lock` (content hashes, grants, approvals), and check licences. Since 6.6a it also holds the project operations behind `concordia plugin` (`PluginProject`: add, remove, list, check, approve, grant, revoke). Since 6.3 it also holds the **native plugin host** (`src/native/`): it loads approved plugin libraries over the script hosts (`NativeBackend`, `ScriptHost`) and bridges their methods into the engine's dynamic tier, with no loader or `unsafe` of its own. Since 6.5b it also holds `PluginsModule` (`src/engine/`), the engine module that loads enabled plugins through `PluginHost`s (the native one here, the WASM one in `concordia-script-wasm`), serves the `plugin.*` methods and offers plugin roles and skills to Studio. Nothing else loads a library, a component or a process.

## Public entry points
- `PluginManifest::parse` (`PluginInfo`, `ModuleDecl` (with `process: Option<ProcessDecl { launcher, args, timeout_s, generator: GenDecl { id, kind, extensions } }>`), `ModuleKind`, `Target`, `Provides`), `ManifestError`, `PluginId` (re-exported from `concordia-evolve-api`, with `IdError` and `RESERVED_BACKLOG_ROW`)
- `PluginsSection` (`PluginEntry`, `PluginSource`, `GitRev`): the `[plugins]` table that `concordia-app`'s `Manifest` holds
- `resolve`, `check_compat`, `Environment` (`current()`), `Resolution`, `ResolveError`, `EVOLVE_API_VERSION` (defined in `concordia-evolve-api`, re-exported here)
- `Lockfile` (`parse`, `to_text`, `upsert`, `insert`, `verdict`, `verdict_with`), `LockEntry`, `Approval`, `Verdict`, `approve`, `approve_first_party`, `grant`
- First-party plugins (6.7a): `FirstParty` (`with(manifest)`, `pinned`, `vouches_for`), `FIRST_PARTY_APPROVER` (`engine:first-party`), `manifest_folder_hash`; `PluginProject::with_first_party`/`approve_first_party`, `check_project_with`. An engine approval counts only through `verdict_with` for an id the engine links, at its pinned hash; `verdict` and `library_verdict` never accept it
- `content_hash` (`ContentHash`), `Capabilities`, `Capability` (`covers(declared, granted)`: scope-aware; `check_trust`), `Scope`, `TRUST_PATHS`, `trust_path_of`
- `Policy` (`new`, `none`, `from_lock`, `for_content`; `check_api(method, ApiAccess::Read|Effect)`, `check_importer`, `check_net`, `dirs(FsRead|FsWrite)`, which re-validates each item and returns `CapabilityError` for a bad one), `Denial` (`grant_line`; into `PluginError::CapabilityDenied`), `glob_matches`, `ASSET_IMPORT_METHOD`: the runtime policy hosts check (M6 6.4, ADR-0141)
- `check_license`, `LicenseExpr`, `ALLOWED_LICENSES`
- **Process modules (6.7b):** `process_providers(&PluginDir, &Lockfile)` → `concordia_gen_api::PluginProvider`s (the `[[gen.plugin]]` runner, `owned_by` the plugin), after the same approval gate as native; `ProcessHost`, the `PluginHost` for `process` modules (wired by `Project::plugins_module`): its providers reach `gen` through 6.5b's `PluginCalls` forwarding, and every run re-checks the approval
- **Native host (6.3):** `NativeHost` (`new(copy_dir)`, `link(id, impl Into<LinkedPlugin>)`, `is_linked`, `load(&PluginDir, &Lockfile, &mut TypeRegistry, HostConfig)`, `load_linked`, `reload(.., &mut World, &MethodRegistry)`, `loaded_libraries`), `NativePlugin` (`id`, `desc`, `host`, `call`, `register_methods`, `unload`, `importers`, `providers`), `LinkedPlugin` (`plugin`, `importers`, `providers`: a linked plugin's in-process importer and gen provider bodies, registered as they are; 6.7a), `PluginDir` (`open`, `id`), `HostError` (`to_api_error`), `PluginCaller`, `EngineHost`; `plan_build(plugin, kind, target)`, `plan_native_build`, `build_plugin` (every native and WASM module; WASM is `--target wasm32-wasip2 --release`, `WASM_TARGET`, 6.6b), `ModuleBuild`, `BuildError` (the body of `concordia plugin build`)
- 6.6a, the project side: `PluginProject` (`open`, `save`, `path_source`, `add` → `AddReport`, `remove`, `approve`, `grant` → `GrantReport`, `revoke`, `list` → `PluginRow`/`ApprovalState`, `plugin_dir`), `check_project(root, only, extra)` → `Problem` (`Severity`, `ProblemKind`), the `PluginCheck` hook (`CheckedPlugin`), `ProjectError`, `read_manifest`, `plugins_section`/`with_plugin`/`without_plugin` (format-preserving `[plugins]` edits), `project_relative`, `git_checkout_dir`, `parse_grant`, `grant_line`, `Scope::union`/`without`/`cli_text`, `rfc3339_utc`
- Review fix S2: `check_test_confirmation`, `ConfirmError`, `CONFIRM_ENV`, `CONFIRM_SECRET`, and the tests' `create_test_secret`/`confirm_for_tests` (`src/confirm.rs`): the test stand-in for the CLI's human confirmation
- 6.5b, the engine side (`src/engine/`): `PluginsModule` (`new(root)`, `with_host`, `with_first_party` (6.7a)), the `PluginHost` trait (`kind`, `load`, `reload`) with `LoadedPlugin` (`extensions` → `PluginCalls`: a plugin's importer and gen provider bodies; `script_host` → its systems at play; `importers`/`providers` → a linked plugin's in-process ones, registered as they are and removed by instance, 6.7a), implemented here for `NativeHost`/`NativePlugin` and by `concordia-script-wasm`'s `WasmPluginHost`; `register_plugin_methods` (any host's methods through `EngineHost`), `PluginSpec`, `ReloadCtx`; the methods `PluginList`, `PluginEnable`, `PluginDisable`, `PluginReload`, `PluginCheckMethod` and their params/results (`PluginStatus`, `PluginToggleParams`/`Result`, `PluginCheckResult`, `PluginProblem`, `MissingPlugin`); `tool_tokens`, `TOOL_TOKEN_BUDGET`
- 6.6b: `new_plugin(NewPlugin { id, kind, dir, engine })` writes a plugin from the one template in `templates/plugin/` (embedded with `include_str!`; `.tmpl` files, never built as workspace members), `parse_new_id`/`suggest_id`, `ScaffoldError`; `package_plugin(dir)` → `Package { name, bytes, hash, files }` (a reproducible ustar archive whose `hash` is the content hash, computed from the archived bytes), `default_package_path`, `inside_content`, `PackageError`.

## The three formats
### `evolve.toml` (one per plugin; Unreal's `.uplugin`)
```toml
[plugin]
id = "acme.hello"            # vendor.name: >= 2 lowercase [a-z0-9-] segments, <= 64 chars (fits plugin:<id>)
version = "0.2.1"            # semver
concordia = ">=0.1, <0.3"    # engine range
evolve_api = "^0.1"          # Evolve API range (EVOLVE_API_VERSION)
license = "MIT OR Apache-2.0" # SPDX expression
description = "Says hello."

[[module]]
kind = "native"              # native | wasm | process
path = "native"              # plugin-relative, stays inside the plugin
targets = ["runtime", "editor"] # runtime | editor | tool (Unreal's Runtime, Editor, Program)

[[module]]
kind = "process"             # an out-of-process gen provider (M6 6.7b)
path = "bin/gen.py"          # the script or executable; not inside target/ or .git/ (the hash must cover it)
targets = ["tool"]
launcher = ["python3", "-I"] # optional; process modules only (as are args, timeout_s and gen)
args = []
timeout_s = 300
gen = { id = "acme-images", kind = "texture", extensions = ["png"] }

[dependencies]
"acme.base" = "^1.2"

[capabilities]               # D2; WASM plugins get only what evolve.lock grants
fs.read = ["assets"]         # project-relative directories (and below; '*' only as a trailing /**), or true
fs.write = false
api.read = true              # method globs, or true
api.mutate = ["scene.*"]
assets.import = true
net = true                   # declared only; never grantable in M6

[provides]                   # informational: names per extension point
components = ["acme.hello.Greeter"]
methods = ["hello.greet"]
# resources, systems, importers, gen_providers, studio_roles, studio_skills
# editor_panels and render_passes are reserved and refused (D1, backlog row
# "Evolve editor panels and render passes")
```

### `concordia.toml [plugins]` (per project)
```toml
[plugins]
"acme.hello" = { path = "plugins/hello" }
"acme.base" = { git = "https://example.com/base.git", rev = "<40-hex commit>", enabled = false }
"acme.gpl" = { path = "plugins/gpl", license_override = "internal tool, never shipped" }
```
`enabled` defaults to true. A `branch` or `tag` is refused: git sources pin a full revision.

### `evolve.lock` (generated; canonical TOML)
```toml
# evolve.lock: generated by Concordia (`concordia plugin add|approve|grant`); do not edit by hand.
version = 1

[[plugin]]
id = "acme.hello"
version = "0.2.1"
source = { path = "plugins/hello" }
hash = "blake3:<64 hex>"
evolve_api = "0.1.0"
dependencies = { "acme.base" = "1.3.0" }
modules = [{ kind = "native", path = "native", targets = ["runtime"] }]
grants = { api = { read = true }, fs = { read = ["assets"] } }
license_override = "..."     # only when the project overrides the licence
approved = { at = "2026-12-05T12:00:00Z", by = "human:dan", hash = "blake3:<64 hex>" }
```
Entries are sorted by id with a fixed field order; inline tables have sorted keys. `Lockfile::parse(text).to_text() == text` for every lock the writer produced.

## Invariants
- Every table denies unknown keys; unknown keys and enum values get "did you mean" from `concordia_core::suggest::did_you_mean`; every error names the field (or quotes the offending line).
- Resolution is deterministic: the load order is Kahn's algorithm with the smallest ready id first; cycles are reported as a closed path starting at their smallest id.
- The content hash is BLAKE3 over a domain tag, then each file's `/`-separated relative path and bytes (both length-prefixed, u64 LE) in sorted path order; `target/` and `.git/` are skipped at any depth; symlinks and non-UTF-8 names are refused. It does not depend on the platform or file creation order.
- `Verdict::Approved` only when a `human:` approval names exactly the current hash and the lock entry's hash is the current hash. `upsert` keeps an entry's approval (tied to the hash it approved) and keeps its grants only when the source and hash are unchanged, returning the grants it dropped (grants are tied to content, review fix S1).
- Grants never exceed the manifest's declaration (`Capability::covers`: a method glob covers what it matches, a directory its subdirectories, a name only itself); `net` is never grantable.
- `Policy` grants nothing by default and drops `net` even from a hand-edited lock. Only pure queries (`Method::PURE`, `HostApi::is_pure_read`) pass on `api.read`; every other method, including side effects such as `scene.save`, needs a matching `api.mutate` glob; `asset.import` needs `assets.import`; a host treats an unknown method as mutating. A `Denial` names the exact grant line. `Policy::for_content(lock, id, current)` grants only when the locked hash is the plugin's current content hash (the WASM host's entry). No `fs.*` grant may be `true` or reach a `TRUST_PATHS` entry (`trust_path_of`, `Capability::check_trust`): refused by `grant`, by `Policy::dirs` at load and reported by `check_project` (review fix S3).
- A forwarded (WASM or process) gen provider id or importer extension that the engine or another plugin serves is refused at enable and reload, naming both owners (`engine/extend.rs::check_clashes`, review fix C3); linked first-party plugins may still replace built-ins.
- `ALLOWED_LICENSES` equals `deny.toml`'s `[licenses] allow` (tested).
- The model and project modules are pure: no wasmtime, no dylibs, no engine types; only `serde`, `toml`, `toml_edit`, `semver`, `blake3`, `thiserror`, `concordia-core` (for `did_you_mean`) and `concordia-evolve-api` (the API version and `PluginId`, one definition shared with plugins). Its only I/O is reading plugin folders, writing `concordia.toml`/`evolve.lock`, and running the `git` command for git sources.
- `[plugins]` edits go through `toml_edit`: comments, spacing and key order survive; a replaced entry keeps its trailing comment; a new `[plugins]` goes at the end, after the file's trailing comments; removing the last entry removes the table and gives its leading comments back. `without_plugin(with_plugin(t)) == t`.
- Operations change memory only; `PluginProject::save` writes `concordia.toml` (only when changed) and the canonical lock. A failed operation writes nothing.
- `add` approves and grants nothing. A re-add keeps grants only for the same source and hash (`AddReport::grants_dropped` otherwise), and the approval stays tied to the hash it approved. `grant` re-locks changed content first (`GrantReport::grants_dropped`). `approve` approves the content on disk now (re-locking a changed hash first). Grants add up (`Scope::union`) and never exceed the declaration; `revoke` cannot take items out of a `true` grant.
- Git sources are cloned with `git clone -- <url>` (a URL starting with `-` is refused) into `.concordia/evolve/git/<rev>` and checked out detached at the pinned revision, which is verified.
- `PluginsModule` state is an engine state (`PluginsHandle`, one mutex); the lock is never held across `Engine::write_text`, which re-enters the module through `documents_changed`.
- The engine's plugins follow `concordia.toml [plugins]`: `started` and every `concordia.toml` document change (including undo/redo) reconcile, loading enabled plugins and unloading disabled ones, except while a play world exists (then `poll` unloads them once it is gone). A plugin that failed to load is listed with its error and not retried until `plugin.enable` asks again. A disabled or failed plugin is inactive: its components read as opaque (`Engine::set_inactive_plugins`).
- `plugin.enable` loads first and writes `enabled = true` only on success (one undo step); `plugin.disable` refuses while the play world holds the plugin's components. No method approves, grants or revokes.
- A plugin's importers are registered in the asset database as `<plugin-id>/<importer>` and its gen providers in `gen`'s registry under their declared ids (`src/engine/extend.rs`); both versions hash the plugin's version with the item's, so a plugin update re-imports and regenerates. Projects without `[assets]` or `[gen]` skip that extension point. Artifact kinds cross as snake case (`texture`, `anim_graph`).
- A plugin's methods are registered in the dynamic tier with `owner = plugin id` and removed with `remove_owner`; every mutating plugin call is journaled with the actor `plugin:<id>`.
- `check_project` gives every problem a suggestion; errors come first per plugin. Later steps add checks by implementing `PluginCheck` (6.5b: tool-size warnings, D5) rather than editing `check.rs`.
- `src/process.rs` maps process modules onto `concordia-gen-api`'s runner (a dependency since 6.7b; `concordia-gen-api` since M19 19.1a, so the hosts link no generator, and Studio offers go to `concordia_evolve_api::PluginOffers`); it starts nothing itself.
- **Packages** (6.6b) hold exactly the files `content_hash` covers, hashed from the same bytes they archive (`hash::ContentHasher`, one hashing path), so a package's hash is what `approve` records. Ustar entries are sorted, under `<id>-<version>/`, with mode 0644, uid/gid 0, mtime 0, no owner names, no directory entries and no compression.
- **The plugin template** (6.6b) is one set of files for both kinds; `new_plugin` fills every `{{name}}` (a unit test renders both kinds) and writes nothing into a folder that isn't empty. `crates/concordia-cli/tests/plugin_templates.rs` builds and tests both kinds, so an SDK change that breaks the template fails there.
- Only `src/native/` and `src/engine/` use the engine (`concordia-api`'s method registry, `concordia-script`, `concordia-script-native`, `concordia-terra`), and only when called.
- **The approval gate comes first:** `NativeHost::load` and `reload` hash the directory and need `Verdict::Approved` before anything else (compat, source check, copy, load). Then the library is copied (`NativeBackend::stage`), the copy's `library_hash` must be the approval's `library_hash` (`Lockfile::library_verdict`), and that copy is what loads (`load_staged`): bytes loaded = bytes approved, even if the module path is in `target/`, which the content hash skips. a refusal is `HostError::NotApproved` → `NotPermitted` with `concordia plugin approve <id>`, and nothing is opened or registered. Linked plugins are not gated (compiled in).
- **A plugin library must speak V2** and describe the manifest's id; its `PluginDesc` is re-validated (`from_json`).
- **One host per plugin (6.7b):** a plugin whose modules need more than one host (`PluginManifest::mixed_kinds`) is refused by `plugin.enable` and `plugin check`, never partly loaded; the fix is one plugin per kind.
- **Process modules need approval too (6.7b, D3):** `process_providers` runs `require_approval` first, so an unapproved or changed plugin runs no program (`HostError::NotApproved`). `list` and `check` count native and process modules as needing approval. `launcher`, `args`, `timeout_s` and `gen` are refused on other kinds; `gen` is required (in M6 a process module is a gen provider; one without it is refused with the line to add) and checked by the `Registrar`'s own rules. The lock's module rows omit them when empty, so native and WASM rows are unchanged.
- **Methods** join the dynamic tier owned by the plugin id; their calls run with an `EngineHost` that sets `actor = plugin:<id>` on mutating Engine API calls. A refused registration leaves none behind. A reload swaps the build behind the registered closures and re-registers only when the method declarations changed (one `tools/list_changed`).

## How to test
`cargo nextest run -p concordia-evolve --lib --test manifest --test resolve --test lock --test license --test project --test process` (`process` needs `python3`). The operations end to end: `cargo nextest run -p concordia-cli --test plugin_cli`. The proptest `lockfile_text_roundtrips` is in `tests/lock.rs`. The policy's unit tests are in `src/policy.rs`; its host-side behaviour is `concordia-script-wasm`'s `tests/plugin.rs`. `concordia-app`'s `project_without_plugins_section_is_unchanged` checks the `[plugins]` wiring. The native host: `just native-fixtures`, then `cargo nextest run -p concordia-evolve --test native_host` (load and unload, approval and tampering, hot reload, static against dylib hashes at 1 and 8 threads, panics in describe/run/call, the dynamic tier). The engine side: `cargo nextest run -p concordia-evolve --test engine --test native_engine` (`native_engine.rs` links the example native plugin into 6.3's `NativeHost`; `tests/common/host.rs` keeps a small fake host for importers, gen and failure paths); the WASM host in an engine is `concordia-script-wasm`'s `tests/engine_plugins.rs`.

## Common tasks
- **Change the plugin template:** edit `templates/plugin/*.tmpl` (placeholders in `scaffold.rs`'s `variables`), then run `plugin_templates` (slow) and `plugin_cli`.
- **Add a capability:** a `Capability` variant (name, `grantable`, `check_item`), its field in `Capabilities` (with a `scope_fn!` deserializer), and `get`/`set`; document it above and in ADR-0141.
- **Add an extension point:** a `Provides` field; bump `EVOLVE_API_VERSION`'s minor (ADR-0140).
- **Change the lock format:** bump `LOCK_FORMAT`, keep reading the old one, and update the writer's field order in `lock/write.rs`.

## Don'ts
- Don't load a native library before the approval gate, and don't add a loader in `src/native/`: reuse `NativeBackend`/`ScriptHost`.
- Don't load code or touch the engine outside `src/native/` and `src/engine/`; the WASM host implements `PluginHost` in `concordia-script-wasm` (hosts check calls against `Policy`).
- Don't write `evolve.lock` with `toml::to_string`; only `Lockfile::to_text` is canonical.
- Don't call `create_test_secret`/`confirm_for_tests` outside tests: the CLI's test stand-in for a human's confirmation (`CONFIRM_ENV` must equal the 64-hex secret in `.concordia/human-confirm.secret`, review fix S2) must never exist in a real project.
- Don't let MCP or an agent call `approve`, `grant` or `revoke`: they are human acts from the CLI (`by` must be `human:<name>`). No Engine API method wraps `PluginProject::approve`/`grant`/`revoke` (tested by `approve_is_refused_over_mcp`).
- Don't edit `concordia.toml` with `toml::to_string`; use `with_plugin`/`without_plugin`.

## References
- ADR-0061 (native ABI, the V2 table), ADR-0141 (native approval), ADR-0143 (dynamic tier); `libloading` and the Rustonomicon only through `concordia-script-native`.
- SemVer 2.0.0 (semver.org) and the `semver` crate's Cargo range syntax (MIT/Apache-2.0).
- TOML 1.0 (toml.io) for the lock writer's escaping and key rules.
- POSIX.1 (IEEE Std 1003.1) `pax`/ustar interchange format, for the package header layout (6.6b).
- BLAKE3 (the BLAKE3 paper and the `blake3` crate, CC0/Apache-2.0).
- SPDX License Expressions (spdx.github.io/spdx-spec, Annex D) for `OR`/`AND`/`WITH`.
- `toml_edit` documentation (MIT/Apache-2.0) for format-preserving edits; Howard Hinnant's public-domain `civil_from_days` algorithm ("chrono-Compatible Low-Level Date Algorithms") for `rfc3339_utc`; the git documentation (`git clone`, `git checkout --detach`).
- Unreal Engine's public plugin documentation (`.uplugin` descriptors, module types Runtime/Editor/Program, per-project enablement, plugin dependencies), concepts only, clean room. By design we differ: semver ranges, a content-hash approval step, capabilities and WASM plugins (ADR-0141). Godot's GDExtension `.gdextension` file and Bevy's `Plugin` trait have no lockfile or approval.

## Status
M6 6.1 (2026-12-05): the pure model. M6 6.6a (2026-12-06): `PluginProject` and `check_project` behind `concordia plugin`. 6.2b (2026-12-06) moved `EVOLVE_API_VERSION`, `PluginId` and `RESERVED_BACKLOG_ROW` to `concordia-evolve-api` (re-exported; `api_version_mismatch_fails_before_load` in `tests/resolve.rs`); 6.6a adds the CLI over `approve`/`grant`; 6.4 (2026-12-06) added `Policy` and scope-aware grant coverage; 6.3 (2026-12-06) added the native host; M6 6.5b (2026-12-06): `PluginsModule` and the `plugin.*` methods, loading from `[plugins]`. M6 6.6b (2026-12-06): the plugin template (`new_plugin`), reproducible packages (`package_plugin`) and WASM builds (`build_plugin`). 6.7a (2026-12-06) added `LinkedPlugin` and first-party (`engine:first-party`) approvals. M6 6.7b (2026-12-06): process modules.

## Engineering rules
These apply to every change, by humans and agents alike.
1. **TDD on every phase.** Write the tests first, see them fail, implement, then refactor.
2. **SOLID.** Depend on abstractions at crate boundaries; extend through traits rather than by editing callers.
3. **No duplicate functionality.** Before writing any implementation, search for existing functionality (grep, `cargo doc`, crate `AGENTS.md` files). Extend or refactor what exists; never write a parallel version.
4. **Single responsibility at every level:** function, type, module and crate.
5. **Small functions** that do one thing.
6. **Validate parameters.** Every function checks its inputs:
   - Rust: encode invariants in types (newtypes, enums, `NonZero*`); validate at boundaries and return `Result` with a descriptive error; use `debug_assert!` for internal invariants. Public APIs never panic on bad input.
   - TypeScript: strict types, plus runtime validation at API and IPC boundaries.
7. **Short comments.** One-line doc comments on public items; no essays, and no comments that restate the code.
8. **Idiomatic code.**
   - Rust: follow the Rust API Guidelines and keep it clippy-clean; `thiserror` in libraries, `anyhow` only in binaries and tests.
   - Editor UI: idiomatic React and TypeScript, with function components, hooks, strict mode, ESLint and Prettier.
