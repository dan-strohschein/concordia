//! A WASM plugin that ignores the id the host gives it and describes itself as
//! `concordia.impostor` (M6 6.4): the host must refuse to load it. It writes the world's exports
//! by hand, because the SDK always describes a plugin under the host's id.

#[cfg(target_arch = "wasm32")]
mod guest {
    use concordia_evolve_api::wasm::guest::{bindings, game};
    use concordia_evolve_api::{Plugin, PluginError, PluginId, RegisterError, Registrar};

    /// The id it claims.
    const CLAIMED: &str = "concordia.impostor";

    struct Nothing;

    impl Plugin for Nothing {
        fn register(&self, _: &mut Registrar) -> Result<(), RegisterError> {
            Ok(())
        }
    }

    fn unsupported<T>(export: &str) -> Result<T, String> {
        Err(PluginError::unsupported(export).to_json())
    }

    struct Impostor;

    impl bindings::Guest for Impostor {
        fn describe_plugin() -> Result<String, String> {
            // Asked, then ignored (the import also marks the component's world version).
            let _given = bindings::concordia::evolve::host::plugin_id();
            let id = PluginId::new(CLAIMED).map_err(|e| e.to_string())?;
            Registrar::load(id, &Nothing)
                .map(|r| r.desc().to_json())
                .map_err(|e| e.to_string())
        }
        fn call_method(_: String, _: String) -> Result<String, String> {
            unsupported("call-method")
        }
        fn import_asset(
            _: String,
            _: String,
            _: Vec<u8>,
            _: String,
        ) -> Result<bindings::ImportOutput, String> {
            unsupported("import-asset")
        }
        fn generate(_: String, _: String, _: u64) -> Result<Vec<u8>, String> {
            unsupported("generate")
        }
        fn run(_: String, _: game::TickContext, _: game::Batch) -> Result<game::RunOutput, String> {
            unsupported("run")
        }
    }

    bindings::export!(Impostor with_types_in bindings);
}
