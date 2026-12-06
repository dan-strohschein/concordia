# concordia-evolve-api

The extension-point API Concordia plugins link (M6, ADR-0140). A plugin implements `Plugin::register` and adds components, resources, systems, Engine API methods (which become MCP tools), importers, gen providers and Studio roles and skills through the `Registrar`. The result is a `PluginDesc`, plain data that crosses the native and WASM plugin boundaries, plus a dispatch table for the plugin's methods.

```rust
use concordia_evolve_api::{MethodDesc, Plugin, RegisterError, Registrar, export_plugin};

#[derive(Default)]
struct Hello;

impl Plugin for Hello {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.method(MethodDesc::new("greet", "Says hello."), |_, _| {
            Ok(serde_json::json!({ "greeting": "hello" }))
        })
    }
}

export_plugin!(Hello);
```

See `AGENTS.md` for the naming rules, invariants and tests.
