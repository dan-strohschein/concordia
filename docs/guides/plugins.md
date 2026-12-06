# Writing Concordia plugins (Evolve)

A plugin adds components, systems, Engine API methods (which become MCP tools), importers, gen providers and Studio roles and skills to a project, without changing the engine. Its descriptor is `evolve.toml` (ADR-0011, ADR-0140); a project enables it in `concordia.toml`'s `[plugins]`, and `evolve.lock` records its hash, grants and approval (ADR-0141).

Plugins come in two kinds:
- **Native** (this section): Rust, trusted, loaded only after a human approves its exact content hash. Hot-reloadable in development, linked statically in shipping builds.
- **WASM** (6.4): sandboxed, with only the capabilities a user grants.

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
1. `concordia plugin build` (for now `concordia_evolve::build_native_plugin`) runs `cargo build -p <crate> --features dylib` and copies the library to the manifest's native module `path` (the platform's extension added when the path names none), e.g. `build/hello_native.so`.
2. `concordia plugin approve <id>` records your approval of the plugin directory's exact BLAKE3 hash. The hash covers the sources and the built library (not `target/` or `.git/`).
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
