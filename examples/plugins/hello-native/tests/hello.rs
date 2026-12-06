//! hello-native on its own: what it registers, and its method against a fake host.

use concordia_evolve_api::{HostApi, PluginError, PluginId, Registrar};
use serde_json::{Value, json};

fn registrar() -> Registrar {
    let id = PluginId::new(hello_native::PLUGIN_ID).unwrap();
    Registrar::load(id, hello_native::plugin().as_ref()).unwrap()
}

/// Answers `entity.spawn` with a fixed id and records every call.
#[derive(Default)]
struct FakeHost {
    calls: Vec<(String, Value)>,
    logs: Vec<String>,
}

impl HostApi for FakeHost {
    fn invoke(&mut self, method: &str, params: Value) -> Result<Value, PluginError> {
        self.calls.push((method.to_owned(), params));
        Ok(json!({"id": "e-1"}))
    }

    fn log(&mut self, message: &str) {
        self.logs.push(message.to_owned());
    }
}

#[test]
fn registers_its_component_system_and_method() {
    let r = registrar();
    let desc = r.desc();
    assert_eq!(desc.id.as_str(), "concordia.hello-native");
    assert_eq!(
        desc.module.components[0].name,
        "concordia.hello-native.Greeter"
    );
    assert_eq!(desc.module.processors[0].name, hello_native::COUNT);
    let names: Vec<&str> = desc.methods.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["hello-native.greet"]);
    assert!(desc.methods[0].desc.mutates, "greet edits the scene");
}

#[test]
fn greet_spawns_a_greeter_through_the_host() {
    let r = registrar();
    let mut host = FakeHost::default();
    let result = r
        .call("hello-native.greet", &json!({"name": "Ada"}), &mut host)
        .unwrap();
    assert_eq!(result, json!({"entity": "e-1", "greeting": "hello, Ada"}));
    assert_eq!(host.calls.len(), 1);
    assert_eq!(host.calls[0].0, "entity.spawn");
    assert_eq!(
        host.calls[0].1["components"]["concordia.hello-native.Greeter"],
        json!({"greeting": "hello, Ada", "count": 0})
    );
    assert_eq!(host.logs, ["hello, Ada"]);
    let err = r
        .call("hello-native.greet", &json!({"name": " "}), &mut host)
        .unwrap_err();
    assert!(matches!(err, PluginError::InvalidParams(_)), "{err:?}");
}
