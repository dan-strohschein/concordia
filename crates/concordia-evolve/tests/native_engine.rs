//! M6 6.5b over 6.3's `NativeHost`: the example native plugin, linked into the test binary,
//! enabled live, its method journaled as the plugin and its system run in play.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::{NATIVE_ID, Rig, Setup, write};
use concordia_api::ApiErrorKind;
use concordia_evolve::{NativeHost, PluginId};
use serde_json::{Value, json};

const GREETER: &str = "concordia.hello-native.Greeter";

/// A project listing the example native plugin, disabled.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let toml = format!(
        "[project]\nname = \"p\"\n\n[plugins]\n\"{NATIVE_ID}\" = {{ path = \"plugins/hello-native\", enabled = false }}\n"
    );
    write(dir.path(), "concordia.toml", &toml);
    write(
        dir.path(),
        "plugins/hello-native/evolve.toml",
        include_str!("../../../examples/plugins/hello-native/evolve.toml"),
    );
    dir
}

/// An engine whose native host `make` builds (given its copy folder), with a scene open.
fn rig_with(make: impl FnOnce(&Path) -> NativeHost) -> Rig {
    let dir = project();
    let host = make(&dir.path().join(".concordia/plugin-copies"));
    let setup = Setup {
        native: Some(Arc::new(host)),
        ..Setup::default()
    };
    let mut rig = Rig::build(dir, setup);
    rig.ok(
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test"}),
    );
    rig
}

/// The example plugin linked in, as a shipping build links first-party plugins.
fn linked() -> Rig {
    let id = PluginId::new(NATIVE_ID).unwrap();
    rig_with(|copies| NativeHost::new(copies).link(id, hello_native::plugin()))
}

fn greet(rig: &mut Rig, name: &str) -> String {
    let out = rig.ok("hello-native.greet", json!({"name": name}));
    out["entity"].as_str().unwrap().to_owned()
}

fn count(rig: &mut Rig, entity: &str, world: &str) -> u64 {
    let greeter = rig.ok(
        "component.get",
        json!({"entity": entity, "component": GREETER, "world": world}),
    );
    greeter["value"]["count"].as_u64().unwrap()
}

#[test]
fn linked_native_plugin_enables_live_and_its_calls_are_the_plugins() {
    let mut rig = linked();
    assert!(!rig.has_method("hello-native.greet"));
    rig.ok("plugin.enable", json!({"id": NATIVE_ID}));
    assert!(rig.has_method("hello-native.greet"));
    let entity = greet(&mut rig, "Ada");
    let history = rig.ok("txn.history", json!({}));
    let last: Value = history["entries"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["actor"], format!("plugin:{NATIVE_ID}"), "{last}");
    assert_eq!(count(&mut rig, &entity, "edit"), 0);
}

#[test]
fn plugin_systems_run_in_play_and_leave_with_the_plugin() {
    let mut rig = linked();
    rig.ok("plugin.enable", json!({"id": NATIVE_ID}));
    let entity = greet(&mut rig, "Ada");
    rig.ok("sim.step", json!({"ticks": 3}));
    let counted = count(&mut rig, &entity, "play");
    assert!(counted > 0, "the plugin's system counted: {counted}");
    assert_eq!(
        count(&mut rig, &entity, "edit"),
        0,
        "the edit world is untouched"
    );
    rig.ok("sim.stop", json!({}));

    rig.ok("plugin.disable", json!({"id": NATIVE_ID}));
    rig.ok("sim.step", json!({"ticks": 3}));
    assert_eq!(
        count(&mut rig, &entity, "play"),
        0,
        "a disabled plugin's system is not in the next play"
    );
}

#[test]
fn reloading_a_linked_native_plugin_is_refused() {
    let mut rig = linked();
    rig.ok("plugin.enable", json!({"id": NATIVE_ID}));
    let err = rig
        .call("plugin.reload", json!({"id": NATIVE_ID}))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted, "{err:?}");
    assert!(err.message.contains("linked"), "{}", err.message);
    assert!(rig.has_method("hello-native.greet"), "it keeps running");
}

#[test]
fn enabling_an_unapproved_native_plugin_is_refused_with_the_approve_line() {
    let mut rig = rig_with(|copies| NativeHost::new(copies));
    let err = rig
        .call("plugin.enable", json!({"id": NATIVE_ID}))
        .unwrap_err();
    let approve = format!("concordia plugin approve {NATIVE_ID}");
    assert!(
        err.data.suggestions.iter().any(|s| s.contains(&approve)),
        "{err:?}"
    );
    assert!(!rig.has_method("hello-native.greet"));
    assert!(
        rig.toml().contains("enabled = false"),
        "nothing was written"
    );
}
