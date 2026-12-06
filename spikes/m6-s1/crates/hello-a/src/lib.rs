//! hello-wasm, shape A: one component, one processor, one method, one gen provider.
use evolve_s1_sdk_a::bindings::concordia::game::types::Phase;
use evolve_s1_sdk_a::*;

struct Hello;

const GREETING: &str =
    r#"{"name":"hello.Greeting","kind":{"Struct":{"fields":[{"name":"count","ty":"U32"}]}}}"#;

impl Plugin for Hello {
    fn describe() -> PluginDesc {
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

    fn call_method(name: String, json: String) -> Result<String, String> {
        match name.as_str() {
            "hello.greet" => api_invoke("entity.spawn", &json),
            _ => Err(unsupported(&name)),
        }
    }

    fn generate(_provider: String, request: String) -> Result<Vec<u8>, String> {
        Ok(request.bytes().rev().collect())
    }

    fn run(_processor: String, _ctx: TickContext, _batch: Batch) -> Result<RunOutput, String> {
        log("hello waves");
        Ok(RunOutput {
            writes: vec![],
            commands: vec![],
        })
    }
}

export_plugin!(Hello);
