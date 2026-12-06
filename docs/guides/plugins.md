# Plugins (Evolve: `concordia-evolve`, `concordia plugin`)

Evolve plugins add components, systems, Engine API methods, importers, gen providers and Studio roles to a project. A plugin is a folder with an `evolve.toml` (the role of Unreal's `.uplugin`); a project enables it in `concordia.toml [plugins]`, and `evolve.lock` records exactly what was enabled, approved and granted. The formats are in `crates/concordia-evolve/AGENTS.md`; trust and capabilities in ADR-0141.

This guide covers the command line and writing WASM plugins. Loading, the Engine API methods (`plugin.list|enable|disable|reload|check`) and native plugins come with later M6 steps.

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
`approve`, `grant` and `revoke` have no Engine API method and no MCP tool, by design (ADR-0141): an agent can propose a plugin and run `add`, `list` and `check`, but trusting code and widening its sandbox are a person's decisions. In an Agent Studio project, the `pre-tool-use` hook also refuses `concordia plugin approve|grant|revoke` to every agent's shell, whatever its role's allowlist says. Unreal has no approval step, because its plugins are trusted code; this is a deliberate difference.

## Plugins in a running engine (6.5b)
With a `[plugins]` section the engine adds the `plugins` module, and every enabled plugin loads when the engine starts. Agents and the editor use the `plugin.*` methods (MCP tools `plugin_list`, `plugin_enable`, …):
- `plugin.list`: each plugin's version, module kinds, whether it is enabled and loaded (and why not), its approval state and grants, and the methods, components, systems, importers and gen providers it adds.
- `plugin.enable {"id": "acme.hello"}` is **live**: the plugin loads, its methods become tools at once (MCP clients get `tools/list_changed`), its components register, and its systems run from the next `sim.play`. It writes `concordia.toml` as one undo step (`txn.undo` disables it again), so a scene must be open. A native plugin must be approved first; enabling an unapproved one is refused with the `approve` line.
- `plugin.disable {"id": …}` follows Unreal: the plugin's tools go at once; its components already in the open scene stay typed until the next `scene.open`, which keeps them as read-only opaque components (saved byte for byte). It is refused while a play world exists, naming the entities that hold the plugin's components: `sim.stop` first.
- `plugin.reload {"id": …}` swaps in a plugin's current build (hot reload).
- `plugin.check` runs `concordia plugin check`'s checks, warns about plugin tool definitions over 2k tokens, and lists **missing plugins**: plugins whose components the open scene keeps opaque, with the component names and how many entities hold them. `plugin.enable` (or `concordia plugin add`) brings them back.

Plugin edits are attributed to `plugin:<id>` in the journal. An MCP server attached to the editor's engine sees the plugin tools too.

### Plugin roles and skills in Agent Studio
A plugin may ship Studio roles and skills. They never join the team by themselves: the admin lists them in `studio/team.toml`, then runs `concordia studio sync`:

```toml
[plugins."acme.hello"]
roles = ["greeter"]    # synced as .claude/agents/plugin-acme-hello-greeter.md
skills = ["greeting"]  # synced as .claude/skills/plugin-acme-hello-greeting/SKILL.md
```

A plugin role names each engine tool explicitly (no `*` patterns), and default roles never gain a plugin's tools.

## WASM plugins
A WASM plugin is a WebAssembly component of the world `concordia:evolve/plugin@0.1.0` (`wit/concordia-evolve/world.wit`, ADR-0144). It is sandboxed: nothing is granted by default, every call runs in a fresh instance with a fuel budget, and its systems follow the gameplay determinism rules (simulated clocks, the engine-seeded `SimRng`, NaN canonicalisation).

### Write one
`examples/plugins/hello-wasm` is the reference. A plugin crate is a `cdylib` + `rlib` depending on `concordia-evolve-api` with the `wasm` feature:

```rust
use concordia_evolve_api::wasm::{RunCtx, WasmPlugin, describe_type, processor};
use concordia_evolve_api::{MethodDesc, Phase, Plugin, RegisterError, Registrar, export_plugin};

#[derive(Default)]
struct Hello;

impl Plugin for Hello {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Counter>())?;                       // "acme.hello.Counter"
        r.system(processor("acme.hello.count", Phase::PostPhysics).writes::<Counter>().build())?;
        r.method(MethodDesc::new("spawn", "Spawns a counter.").mutating(), |params, host| {
            host.invoke("entity.spawn", serde_json::json!({"components": {}}))
        })
    }
}

impl WasmPlugin for Hello {
    fn run(&self, processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let mut counters: Vec<Counter> = ctx.read()?;
        counters.iter_mut().for_each(|c| c.count += 1);
        ctx.write(&counters)
    }
}

export_plugin!(Hello);
```

- `Plugin::register` declares everything (names are `<plugin-id>.<Item>`; methods `<id-last-segment>.<verb>`).
- `WasmPlugin` holds the bodies: `run` (systems), `import_asset` (importers) and `generate` (gen providers). Each defaults to `unsupported: this plugin does not provide <export>`, so write only what the plugin provides. Method bodies are the handlers given to `Registrar::method`; they reach the engine through `HostApi::invoke`.
- Build with `cargo build --target wasm32-wasip2 --release` (the repo's own plugins build in `just wasm`), and point the `[[module]]` (`kind = "wasm"`) `path` at the `.wasm`.

### Capabilities
Declare what the plugin needs in `evolve.toml`'s `[capabilities]`; a user grants it (or less) with `concordia plugin grant <id> <capability>[=<scope>]`, recorded in `evolve.lock` (ADR-0141). Grants can only narrow a declaration.

| Capability | Scope | What it allows | Without it |
|---|---|---|---|
| `api.read` | method globs (`"scene.*"`, `"entity.get"`) or `true` | read-only Engine API methods matching a glob, through `api-invoke` | −32020 `CapabilityDenied` |
| `api.mutate` | method globs or `true` | mutating methods matching a glob; they run as `plugin:<id>` through the command log (undoable, journaled). An unknown method counts as mutating | −32020 |
| `fs.read` | project-relative directories (`"assets/hello/**"`) or `true` | read-only WASI preopens of those directories, at the same relative paths | the paths don't exist for the plugin |
| `fs.write` | project-relative directories or `true` | read-write preopens | the paths don't exist or are read-only |
| `assets.import` | importer names or `true` | the `asset.import` method, and serving as the named importers | −32020 |
| `net` | hosts or `true` | nothing in M6: it is declared only, never grantable, and the sandbox has no network | refused at grant time |

- A glob's `*` matches any run of characters; a directory covers everything below it, and `*` in a directory is allowed only as a trailing `/**`. Nothing outside the project is reachable, even through a symlink.
- A denial names the exact grant: `plugin concordia.hello-wasm was not granted api.mutate=entity.spawn`, with `concordia plugin grant concordia.hello-wasm api.mutate=entity.spawn` first in the error's `suggestions`.
- A plugin can't pick its actor: the host sets `actor` to `plugin:<id>` on every mutating call and strips it from reads.
- Fuel (`WasmConfig::fuel`, 10M instructions per call plus 50k per batch row for systems) stops a runaway plugin with `out of fuel: the plugin call used its whole fuel budget`; the capability check runs in the host and costs the guest no fuel.

### World versions
The host loads components built against its own world minor version and the previous one (N-1). An older component fails to load with an error naming both versions; rebuild it against the current `concordia-evolve-api`.

## Differences from other engines
- **Unreal:** a plugin is trusted code with a `.uplugin` descriptor and module types; Evolve's `evolve.toml` plays that role. Sandboxed WASM plugins, capabilities and grants have no Unreal counterpart (by design, ADR-0141).
- **Godot:** GDExtension is native and trusted; EditorPlugin is editor-only. Neither is sandboxed.
- **Bevy:** `Plugin::build` is a compile-time Rust trait, our static-link path; it has no runtime plugin sandbox.
