//! hello-wasm, shape B: one component, one processor, one method, one gen provider.
#![allow(missing_docs)]
wit_bindgen::generate!({
    world: "hello:plugin/hello",
    path: ["../../../../wit/concordia-game", "../../wit/evolve-b", "wit"],
    generate_all,
});

use concordia::evolve::api::api_invoke;
use concordia::evolve::types::{MethodDesc, PluginDesc};
use concordia::game::host::log;
use concordia::game::types::{Batch, Phase, ProcessorDesc, RunOutput, TickContext};
use exports::concordia::evolve::{generator, methods, plugin, processors};

struct Hello;

const GREETING: &str =
    r#"{"name":"hello.Greeting","kind":{"Struct":{"fields":[{"name":"count","ty":"U32"}]}}}"#;

impl plugin::Guest for Hello {
    fn describe_plugin() -> PluginDesc {
        PluginDesc {
            id: "hello".into(),
            version: "0.1.0".into(),
            components: vec![GREETING.into()],
            processors: vec![ProcessorDesc {
                name: "hello.wave".into(),
                phase: Phase::PrePhysics,
                reads: vec![],
                writes: vec!["hello.Greeting".into()],
                with: vec![],
                without: vec![],
                receives: vec![],
                after: vec![],
                before: vec![],
            }],
            methods: vec![MethodDesc {
                name: "hello.greet".into(),
                schema: r#"{"type":"object"}"#.into(),
            }],
            importers: vec![],
            generators: vec!["hello.noise".into()],
        }
    }
}

impl methods::Guest for Hello {
    fn call_method(name: String, json: String) -> Result<String, String> {
        match name.as_str() {
            "hello.greet" => api_invoke("entity.spawn", &json),
            _ => Err(format!("unknown method {name}")),
        }
    }
}

impl generator::Guest for Hello {
    fn generate(_provider: String, request: String) -> Result<Vec<u8>, String> {
        Ok(request.bytes().rev().collect())
    }
}

impl processors::Guest for Hello {
    fn run(_processor: String, _ctx: TickContext, _batch: Batch) -> Result<RunOutput, String> {
        log("hello waves");
        Ok(RunOutput {
            writes: vec![],
            commands: vec![],
        })
    }
}

export!(Hello);
