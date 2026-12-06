# ADR-0141: Plugin trust, capabilities and the lockfile
- Status: Accepted (M6 gate, 6.8, 2026-12-06; written as a 6.0 stub 2026-12-05, completed by 6.1 (lockfile), 6.6a (CLI), 6.3 (native approval), 6.4 (WASM capabilities), 6.6b (packages), 6.7a (first-party plugins) and 6.7b (process modules))
- Date: 2026-12-05
- Builds on: ADR-0011 (Evolve), ADR-0022 (supply chain), ADR-0080 (Studio scopes)

## Context
Native plugins are trusted code with full engine privileges. The M2 WASM host gives every component the same fixed, closed imports and has no per-module gating. M6 needs explicit trust and scoped capabilities that a user grants (decisions D2 and D3).

## Decision
- **Native:** a plugin loads only when `evolve.lock` holds a human approval of its exact BLAKE3 content hash (directory files in sorted order, excluding `target/`). `concordia plugin approve` is CLI-only and refused over MCP. A changed hash means the plugin is not loaded until it is re-approved.
- **WASM:** nothing is granted by default. The named, scoped grants are `fs.read`/`fs.write` (project-relative preopens), `api.read`, `api.mutate` (method globs, run as `plugin:<id>`) and `assets.import`. `net` is declared but cannot be granted in M6. A denial returns −32020 `CapabilityDenied`, with the grant line in `suggestions`. Fuel stops runaway plugins.
- **Granularity: scoped grants** (spike S1, 2026-12-05). `api.read` and `api.mutate` take method globs, and `fs.read` and `fs.write` take project-relative directory globs; `true` means every method or directory. A gated host call costs 174.7 ns with a boolean check and 253.6 ns with 5 globs: +79 ns, under the ≤ 1 µs bar. The gate runs in the host, so it costs no fuel (321 per call either way), and a guest that keeps retrying denied calls is still bounded by its fuel.
- **`evolve.lock`** (canonical TOML) records id, version, source (a path, or git with a full revision), hash, `evolve_api`, the resolved dependencies, modules, grants and `approved { hash, by, at }`.
- **Unreal has no approval step**, because its plugins are trusted code. This is a difference by design.

### The lockfile and the content hash (6.1, `concordia-evolve`)
- **Format:** canonical TOML written only by `Lockfile::to_text`. A header comment says the file is generated, then `version = 1`, then one `[[plugin]]` per plugin sorted by id. Fields come in a fixed order: `id`, `version`, `source` (`{ path }` or `{ git, rev }` with a full 40-hex `rev`), `hash`, `evolve_api` (the API version it was resolved against), `dependencies` (id → resolved version), `modules`, `grants`, the optional `license_override`, and the optional `approved = { at, by, hash }`. Values are one-line inline TOML with sorted keys and every control character escaped. `parse(to_text(lock)) == lock` and the text is a fixed point (proptested).
- **Content hash:** `blake3:<64 hex>`, BLAKE3 over a domain tag, then each file's `/`-separated relative path and bytes, both length-prefixed (u64 LE), in sorted path order. `target/` and `.git/` are skipped at any depth. Symlinks and non-UTF-8 names are refused. The hash doesn't depend on the platform or file creation order.
- **Approval:** `approve(lock, id, by, at)` records the entry's current hash and needs `by = human:<name>` and an RFC 3339 UTC `at`. `Lockfile::verdict(id, current)` is `Approved` only if the approval and the entry both name `current`; otherwise it is `NeedsApproval { NotLocked | NotApproved | HashChanged { approved, current } }`. Re-locking (`upsert`) keeps grants and the old approval, so a changed hash always needs a new approval.
- **Grants:** `grant(lock, manifest, capability, scope)` refuses `net`, capabilities the manifest doesn't declare, and scopes wider than the declaration.
- **Licences:** a licence outside `deny.toml`'s allow list is refused unless `[plugins]` gives a `license_override` reason, which the lock records.

### Native approval (6.3, `concordia-evolve`'s `NativeHost`)
- **The gate runs before anything is opened:** `NativeHost::load` and `reload` hash the plugin directory (`content_hash`) and require `Lockfile::verdict(id, &hash) == Approved`. Otherwise they return `HostError::NotApproved { id, reason }` (`NotLocked`, `NotApproved`, or `HashChanged` with both hashes), which the Engine API reports as `NotPermitted` (−32016) with `concordia plugin approve <id>` in `suggestions`. No library is copied or opened and no type is registered.
- **What the hash covers:** the plugin directory, so its sources and anything else in it; `target/` and `.git/` are skipped. A source edit changes it, so it needs a new approval; a hot reload is gated like a first load.
- **The library has its own hash (`library_hash`).** The module path may lie in `target/`, which the content hash skips, so the approval alone wouldn't cover the binary. `concordia plugin approve` therefore also records `approved.library_hash`, the BLAKE3 hash (its own domain tag) of the built library, when one exists. An approval without one covers no library (`LibraryNotApproved`); a different library is `LibraryChanged`. Both are `NotApproved` → `NotPermitted`, with the approve suggestion. The field is optional in the lock (lock format 1 is unchanged; absent means no library approved).
- **Bytes loaded = bytes approved.** The host copies the library first (copy-on-load, `NativeBackend::stage`), hashes *the copy*, checks it against `library_hash`, and loads that same copy (`load_staged`); a refused copy is deleted. A file swapped after the content check is either refused (swapped before the copy) or never read (swapped after it). The content hash is still checked first, so an unapproved plugin opens no file.
- **Then, in order:** the manifest's engine and Evolve API ranges (`check_compat`), the hidden-state source check on `src/` (as for native scripts), the copy and its library-hash check, loading the copy, the V2 descriptor (re-validated by `PluginDesc::from_json`, and its id must be the manifest's), and registration.
- **Statically linked plugins are not gated at load:** they were compiled into the shipping binary, which is the trust decision (D4's dogfood plugins have pinned hashes for the same reason).
- **Native plugins are not capability-gated:** they run with the engine's privileges (that is why they need approval); their Engine API calls are attributed to `plugin:<id>`. Capabilities are WASM's (6.4).

### The CLI (6.6a, `concordia plugin`)
- **Human-only, CLI-only:** `approve`, `grant` and `revoke` exist only as `concordia plugin` subcommands over `concordia_evolve::PluginProject`. No Engine API method or MCP tool wraps them (`plugin_cli.rs::approve_is_refused_over_mcp`), so an agent connected to the engine can't trust code or widen a sandbox.
- **The approver** is `human:` plus the slugged `git config user.name`, else `$USER`, validated as an `Actor`. There is no flag, so no caller can record another actor kind. `approve` approves the content on disk at that moment (re-locking a changed hash first) and prints the hash.
- **`add`** approves and grants nothing. It refuses a plugin whose dependencies the project lacks, and a licence outside the policy without `--license-override`. Git sources are checked out at the pinned revision under `.concordia/evolve/git/<rev>`.
- **Grants** are `<capability>[=<item>,…]`: no `=` grants what the manifest declares, `=true` everything. Grants add up and never exceed the declaration, a directory's trailing `/` is dropped (so the −32020 suggestion `fs.read=assets/` works as printed), and `net` is refused. `revoke` takes back a capability or some of its items, but not items of a `true` grant.
- **The human-only boundary is the CLI plus the Studio hook (6.5b):** an agent with a shell could still run the CLI, so the Studio policy denies `concordia plugin approve|grant|revoke` to every role, whatever its shell allowlist (`Policy::bash`, enforced by the `pre-tool-use` hook `studio sync` installs; `hook_pre_tool_use.rs::agents_cannot_run_plugin_approve_grant_or_revoke`). The check finds `plugin <verb>` anywhere in the command, however the binary is reached (a path, `cargo run -- …`, after `&&`, inside `$(…)`); over-matching (e.g. an `echo`) is accepted on this boundary.
- **`check`** reports manifest, schema (`[provides]` names, D5/D6), licence, capability, lock and resolution problems, each with a suggestion, and exits 1 on errors. Later checks plug in through the `PluginCheck` trait (6.5b: tool-size warnings).
### WASM capabilities (6.4, `concordia-evolve::Policy`, `concordia-script-wasm`)
- **The policy** (`Policy::from_lock(entry)`) holds the entry's grants with `net` removed, and lives on each call's store data. The host checks it before the guest's `api-invoke` reaches the engine, so a denied call costs the guest no fuel and the host never sees it.
- **`api.read` / `api.mutate`:** a method is mutating if the engine's registry says so (`HostApi::mutates`); an unknown method counts as mutating. Mutating methods need a matching `api.mutate` glob, others `api.read`. `asset.import` needs `assets.import` instead. A mutating call's params get `actor = plugin:<id>` (overwriting anything the guest set); a read's `actor` is removed, so a plugin never acts as anyone else and its edits are journaled as `plugin:<id>`.
- **`fs.read` / `fs.write`:** each granted project-relative directory becomes a WASI preopen of the same guest path (`true` preopens the project as `.`); writes are `ReadWrite`, reads `ReadOnly`. `*` is allowed only as a trailing `/**`. Each directory is re-validated at load (a hand-edited lock with `..`, an absolute path or an inner `*` refuses the load), as is one that resolves outside the project (a symlink); a missing one is skipped. WASI's capability-based directories (cap-std) keep `..` and symlinks inside each preopen.
- **`assets.import`:** covers `asset.import` and the plugin's own importers (`import-asset` is refused for an importer name outside the scope).
- **`net`:** `grant` refuses it; a hand-edited lock's `net` is dropped by `Policy::new`; the WASI context disables TCP, UDP and name lookup whatever the lock says.
- **Denials** are `PluginError::CapabilityDenied { plugin, capability, scope }`, which the engine maps to `ApiError::capability_denied` (−32020) with `concordia plugin grant <id> <capability>=<scope>` first in `suggestions`.
- **Grant coverage is scope-aware** (`Capability::covers`): a declared method glob covers the globs and names it matches (`entity.*` covers `entity.spawn`), a declared directory covers its subdirectories, and an importer name covers only itself. So the exact grant line a denial suggests is always grantable within the declaration.

<!-- TODO(6.8, after 6.7a #433 and 6.7b #434 merge): check their "First-party plugins" and
     process-module sections against what merged, and add their gate evidence below. -->

## Verified at the M6 gate (6.8)
- `m6_add_approve_grant`: `concordia plugin add`, `approve` and `grant` through the binary record the content hash, the library hash, `approved { hash, by = human:<git user>, at }` and the declared `api.mutate` scope (never `net`).
- `m6_denied_capability`: an ungranted call over MCP is −32020 with `concordia plugin grant concordia.hello-wasm api.mutate=entity.spawn` as `suggestions[0]`, and running that line makes the call work.
- `m6_tampered_native_refused`: one added line in the approved library, or in the plugin's source, is refused with the `approve` line until a human approves again.
- `m6_native_hot_reload`: a swapped library is refused by `plugin.reload` until approved, then reloads mid-simulation.
- `just gate-tests M6` also runs 6.3's tamper, library-hash and bytes-loaded tests, 6.4's grant, fs-scope and `net` tests, and 6.6b's reproducible package.

## Consequences
- The CLI (6.6a) wraps `approve` and `grant`; hosts (6.3, 6.4) call `verdict` and read `grants`. Native approval and WASM capability enforcement are completed by 6.3 and 6.4.
- A lock-format change bumps `version` and keeps reading the old one.

## Alternatives considered
- Trusting a plugin on first use without approval: rejected, because it is a supply-chain risk.
- Signing: deferred to the registry backlog item.
