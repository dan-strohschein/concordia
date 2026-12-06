# Plugins (Evolve: `concordia-evolve`, `concordia plugin`)

Evolve plugins add components, systems, Engine API methods, importers, gen providers and Studio roles to a project. A plugin is a folder with an `evolve.toml` (the role of Unreal's `.uplugin`); a project enables it in `concordia.toml [plugins]`, and `evolve.lock` records exactly what was enabled, approved and granted. The formats are in `crates/concordia-evolve/AGENTS.md`; trust and capabilities in ADR-0141.

This guide covers the command line and native plugins. Native plugins (Rust, trusted, loaded only after a human approves their exact content hash) are below; WASM plugins (sandboxed, with only the capabilities a user grants) come with 6.4, and the Engine API methods (`plugin.list|enable|disable|reload|check`) with later M6 steps.

## The command line
Every command takes `--project <dir>` (default: the current folder). They edit `concordia.toml` and `evolve.lock` directly, so run them with the editor closed, or reopen the project afterwards.

### `concordia plugin add <path>` or `add <git-url> --rev <40-hex commit>`
- Reads the plugin's `evolve.toml`, checks its licence, resolves it with the project's enabled plugins (engine and Evolve API ranges, dependency versions), then writes its `[plugins]` entry and its `evolve.lock` entry.
- **Paths** are stored project-relative with `/` (a sibling folder becomes `../shared/x`).
- **Git sources** must pin a full commit: a branch or tag is refused. The checkout goes to `.concordia/evolve/git/<rev>` (git-ignored) and is reused while it is at that revision.
- **Dependencies first:** a plugin whose dependency the project doesn't have is refused, naming it; add the dependency, then the plugin.
- **Licences** outside the engine's permissive policy (`deny.toml`) are refused unless you pass `--license-override "<reason>"`, which `[plugins]` and the lock record.
- **Nothing is approved or granted.** For native modules it prints the `concordia plugin approve <id>` line; for WASM modules it prints each declared capability as a `concordia plugin grant` line.
- Your `concordia.toml` keeps its comments, spacing and key order: only the plugin's own line changes. Adding a plugin again updates it and keeps its grants; an approval stays valid only while the content hash is unchanged.

### `concordia plugin remove <id>`
Removes the entry from `[plugins]` and `evolve.lock`. It is refused while another plugin depends on it, naming them. The plugin's files stay.

### `concordia plugin list [--json]`
One row per plugin, sorted by id: version, source, enabled, approval (`approved`, `needs approval (not locked | not approved | hash changed)`, `not required` without native modules) and grants. `--json` prints `{ "plugins": [...] }` with the locked hash and the approval record; the output is the same for the same files.

### `concordia plugin check [<id>] [--json]`
Reports problems, each with a suggestion, and exits 1 if any is an error:
- **manifest:** a missing or invalid `evolve.toml`, or an id that differs from its `[plugins]` key;
- **schema:** `[provides]` names: components must be `<plugin-id>.<Type>`, methods `<last-id-segment>.<verb>`;
- **license:** outside the policy without `license_override`;
- **capability:** grants the manifest no longer declares, wider than declared, `net`, or grants on a plugin without WASM modules (a warning);
- **lock:** not locked, a changed source, version or content hash, a native plugin without a current approval, and lock entries the project no longer lists (a warning);
- **resolution:** missing dependencies, version conflicts and cycles.

Tool definitions over 2k tokens (decision D5) are reported once plugin methods load.

### `concordia plugin build <id> [--target-dir <dir>]`
Builds the plugin's native module: `cargo build -p <its package> --features dylib`, then copies the library to the manifest's native module `path` (the platform's extension added when the path names none). Cargo's output goes to `--target-dir`, by default the plugin's `target/` (which the content hash skips). The new library changes the content hash, so it prints the `approve` line to run after reviewing.

### `concordia plugin approve <id>`
Approves the plugin's content as it is on disk now: `evolve.lock` records `approved = { hash, by, at }`. Native modules load only with an approval of their exact content hash; any change to the files needs a new approval.
- **The approver** is `human:` plus your `git config user.name`, lowercased with other characters as `-` (e.g. `human:dan-strohschein`), or `$USER` without one. No flag sets it.
- Review the code first: native plugins run with the engine's full privileges.

### `concordia plugin grant <id> <capability>[=<item>,…]` and `revoke`
- Capabilities: `fs.read` and `fs.write` (project-relative folders), `api.read` and `api.mutate` (Engine API method globs such as `scene.*`), `assets.import` (importer names). `=true` means everything; no `=` means everything the plugin declares.
- Grants add up: `grant x fs.read=assets` then `grant x fs.read=data` leaves `["assets", "data"]`. A grant never reaches beyond the plugin's declaration.
- `net` is declared only: it cannot be granted in this version.
- `revoke <id> <capability>` takes the whole capability back; `revoke <id> fs.read=assets` takes back one folder.
- When a WASM plugin uses a capability it lacks, the engine answers −32020 `CapabilityDenied`, and its first suggestion is the exact `grant` line.

## Human-only, CLI-only
`approve`, `grant` and `revoke` have no Engine API method and no MCP tool, by design (ADR-0141): an agent can propose a plugin and run `add`, `list` and `check`, but trusting code and widening its sandbox are a person's decisions. Unreal has no approval step, because its plugins are trusted code; this is a deliberate difference.

## Native plugins (M6 6.3)

### The crate
A native plugin is a Rust crate that links `concordia-evolve-api` (and the guest SDK, `concordia-script-guest`, for its types and systems). See `examples/plugins/hello-native/`.

```toml
[lib]
crate-type = ["rlib", "cdylib"]

[features]
dylib = []   # export the native C ABI from the cdylib
```

```rust
#[derive(Default)]
pub struct HelloNative;

impl Plugin for HelloNative {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Greeter>())?;                       // concordia.hello-native.Greeter
        r.system(processor(COUNT, Phase::PostPhysics).writes::<Greeter>().build())?;
        r.method(MethodDesc::new("greet", "Spawns a Greeter.").mutating().params::<GreetParams>(), greet)
    }

    fn run(&self, system: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match system {
            COUNT => count(ctx),
            other => Err(format!("no system {other}")),
        }
    }
}

export_plugin!(HelloNative, "concordia.hello-native");
```

- `register` declares everything; names are namespaced by the plugin id (components and systems `<id>.<Name>`, methods `<id-last-segment>.<verb>`).
- `run` is the systems' bodies, as a script module's `run`: read and write columns through the `RunCtx`. Keep no state between runs; the host's source check refuses mutable statics in `src/`.
- A method gets its params as JSON and reaches the engine only through `HostApi::invoke`. Its edits are recorded as `plugin:<id>`.
- `export_plugin!(T, "<id>")` gives the static-link entry `plugin()`, `PLUGIN_ID` and, under the crate's `dylib` feature, the C exports. A dylib needs the id: the one-argument form refuses the `dylib` feature.

### Build, approve, load
1. `concordia plugin build <id>` runs `cargo build -p <crate> --features dylib` and copies the library to the manifest's native module `path` (the platform's extension added when the path names none), e.g. `build/hello_native.so`.
2. `concordia plugin approve <id>` records your approval of the plugin directory's exact BLAKE3 hash (not `target/` or `.git/`) and of the built library's own hash (`library_hash`), wherever the module path points. The host hashes the copy it is about to load, so only the approved bytes run.
3. The host refuses a plugin whose current hash isn't approved, with `NotPermitted` and the suggestion `concordia plugin approve <id>`, and loads nothing. **Any change, a rebuild included, needs a new approval.**

### Hot reload
A reload loads the new build (approved again), migrates changed component layouts through reflection (all or nothing; ADR-0061) and runs the new systems from the next tick. If its methods changed, they are re-registered and MCP clients get `tools/list_changed`. A reload may not rename or remove systems or types (that needs a new play session).

### Panics
A panic in `register`, a system or a method never crosses the ABI: a load fails with the panic's message, a system is disabled and reported as a fault (the rest keeps running), and a method returns `ScriptFailed` with the message.

### Shipping
A shipping build links enabled native plugins statically (`NativeHost::link(id, plugin())`, the `ModuleSource::Linked` path). The same code runs either way, so static and dylib builds give identical world hashes.

### Compared with other engines
- **Unreal:** `evolve.toml` is the `.uplugin`; a native module is a plugin module; per-project enablement and dependencies match. By design we differ: plugins enable live, and native code needs an approval of its hash.
- **Godot:** GDExtension is the closest match (a C interface the engine loads); EditorPlugin is deferred.
- **Bevy:** `Plugin::build` is our static-link path.
