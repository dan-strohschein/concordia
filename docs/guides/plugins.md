# Writing Evolve plugins

Evolve plugins extend the engine without forking it (ADR-0011). A plugin is a directory with an `evolve.toml`, enabled per project in `concordia.toml`'s `[plugins]` and pinned in `evolve.lock`. This guide grows with M6; this part covers **WASM plugins** (M6 6.4).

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
