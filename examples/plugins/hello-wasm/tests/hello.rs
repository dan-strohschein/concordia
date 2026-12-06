//! hello-wasm built natively: its registration, method and provider (the WASM build is checked
//! by `concordia-script-wasm`'s `tests/plugin.rs`).

use concordia_evolve_api::wasm::WasmPlugin;
use concordia_evolve_api::{HostApi, PluginError, PluginId, Registrar};
use hello_wasm::{COUNT, HelloWasm, NOISE, noise_wav};
use serde_json::{Value, json};

fn registrar() -> Registrar {
    Registrar::load(PluginId::new("concordia.hello-wasm").unwrap(), &HelloWasm).unwrap()
}

/// Answers `entity.spawn` with a fixed id.
#[derive(Default)]
struct FakeEngine(Vec<(String, Value)>);

impl HostApi for FakeEngine {
    fn invoke(&mut self, method: &str, params: Value) -> Result<Value, PluginError> {
        self.0.push((method.to_owned(), params));
        Ok(json!({"id": "e-1"}))
    }

    fn log(&mut self, _message: &str) {}
}

#[test]
fn registers_a_component_a_system_a_method_and_a_provider() {
    let r = registrar();
    let desc = r.desc();
    assert_eq!(
        desc.module.components[0].name,
        "concordia.hello-wasm.Counter"
    );
    assert_eq!(desc.module.processors[0].name, COUNT);
    assert_eq!(desc.methods[0].name, "hello-wasm.spawn_counter");
    assert_eq!(desc.gen_providers[0].id, NOISE);
}

#[test]
fn spawn_counter_calls_entity_spawn() {
    let mut engine = FakeEngine::default();
    let out = registrar()
        .call(
            "hello-wasm.spawn_counter",
            &json!({"start": 2}),
            &mut engine,
        )
        .unwrap();
    assert_eq!(out, json!({"id": "e-1"}));
    assert_eq!(engine.0[0].0, "entity.spawn");
    assert_eq!(
        engine.0[0].1["components"]["concordia.hello-wasm.Counter"]["count"],
        2
    );
}

#[test]
fn noise_is_seeded_and_bounded() {
    let wav = HelloWasm
        .generate(NOISE, &json!({"samples": 16}), 9)
        .unwrap();
    assert_eq!(wav, noise_wav(16, 9));
    assert_ne!(wav, noise_wav(16, 10));
    let too_many = HelloWasm.generate(NOISE, &json!({"samples": 1_000_000}), 9);
    assert!(
        matches!(too_many, Err(PluginError::InvalidParams(_))),
        "{too_many:?}"
    );
}
