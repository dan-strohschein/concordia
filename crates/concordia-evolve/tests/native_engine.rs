//! M6 6.5b over 6.3's `NativeHost`: the example native plugin, linked into the test binary,
//! enabled live, its method journaled as the plugin and its system run in play.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::{NATIVE_ID, Rig, Setup, write};
use concordia_api::ApiErrorKind;
use concordia_evolve::{NativeHost, PluginId};
use concordia_evolve_api::{MethodDesc, Phase, Plugin, RegisterError, Registrar};
use concordia_reflect::Reflect;
use concordia_script_guest::{RunCtx, describe_type, processor};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const GREETER: &str = "concordia.hello-native.Greeter";

/// The test plugins linked beside the example: their ids.
const TALLY: &str = "acme.tally";
const CLASH: &str = "acme.clash";
const OTHER_CLASH: &str = "other.clash";
/// A linked plugin with in-process importer and gen provider bodies (6.7a's seam).
const INPROC: &str = "acme.inproc";
/// A second one, for overlapping providers.
const INPROC_TWO: &str = "acme.inproc-two";

/// A project listing the example native plugin and the test plugins, all disabled.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut toml = format!(
        "[project]\nname = \"p\"\n\n[plugins]\n\"{NATIVE_ID}\" = {{ path = \"plugins/hello-native\", enabled = false }}\n"
    );
    write(
        dir.path(),
        "plugins/hello-native/evolve.toml",
        include_str!("../../../examples/plugins/hello-native/evolve.toml"),
    );
    for id in [TALLY, CLASH, OTHER_CLASH, INPROC, INPROC_TWO] {
        toml += &format!("\"{id}\" = {{ path = \"plugins/{id}\", enabled = false }}\n");
        let manifest = format!(
            "[plugin]\nid = \"{id}\"\nversion = \"1.0.0\"\nconcordia = \"*\"\nevolve_api = \"^0.1\"\nlicense = \"MIT\"\ndescription = \"A test plugin.\"\n\n[[module]]\nkind = \"native\"\npath = \"build/test\"\ntargets = [\"runtime\", \"editor\"]\n"
        );
        write(dir.path(), &format!("plugins/{id}/evolve.toml"), &manifest);
    }
    write(dir.path(), "concordia.toml", &toml);
    dir
}

/// A counter `acme.tally.count` adds 10 to every tick.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "acme.tally.Tally", default)]
struct Tally {
    n: u32,
}

/// `acme.tally`: [`Tally`], its system, and a read-only method.
struct TallyPlugin;

impl Plugin for TallyPlugin {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Tally>())?;
        r.system(
            processor("acme.tally.count", Phase::PostPhysics)
                .writes::<Tally>()
                .build(),
        )?;
        r.method(MethodDesc::new("peek", "Reads nothing."), |_, _| {
            Ok(json!("peek"))
        })
    }

    fn run(&self, _: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let mut tallies: Vec<Tally> = ctx.read()?;
        for t in &mut tallies {
            t.n += 10;
        }
        ctx.write(&tallies)
    }
}

/// A plugin with methods `clash.<verbs>`.
struct Methods(&'static [&'static str]);

impl Plugin for Methods {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        for verb in self.0 {
            r.method(MethodDesc::new(verb, "A test method."), |_, _| {
                Ok(json!(null))
            })?;
        }
        Ok(())
    }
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
    let id = |text: &str| PluginId::new(text).unwrap();
    rig_with(|copies| {
        NativeHost::new(copies)
            .link(id(NATIVE_ID), hello_native::plugin())
            .link(id(TALLY), Box::new(TallyPlugin))
            .link(id(CLASH), Box::new(Methods(&["first", "second"])))
            .link(id(OTHER_CLASH), Box::new(Methods(&["second"])))
    })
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

/// `clash.quiet` (declared read-only) and `clash.loud` (mutating) both spawn an entity.
struct Spawns;

impl Plugin for Spawns {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        let spawn = |_: &Value, host: &mut dyn concordia_evolve_api::HostApi| {
            host.invoke("entity.spawn", json!({"components": {}}))
        };
        r.method(MethodDesc::new("quiet", "Says it only reads."), spawn)?;
        r.method(MethodDesc::new("loud", "Spawns.").mutating(), spawn)
    }
}

/// M6 review S7: trusted native plugins keep to their declaration too.
#[test]
fn a_native_method_declared_read_only_cannot_mutate() {
    let id = PluginId::new(CLASH).unwrap();
    let mut rig = rig_with(|copies| NativeHost::new(copies).link(id, Box::new(Spawns)));
    rig.ok("plugin.enable", json!({"id": CLASH}));
    let err = rig.call("clash.quiet", json!({})).unwrap_err();
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::NotPermitted,
        "{err:?}"
    );
    rig.ok("clash.loud", json!({}));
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

fn tally(rig: &mut Rig, entity: &str) -> u64 {
    let got = rig.ok(
        "component.get",
        json!({"entity": entity, "component": "acme.tally.Tally", "world": "play"}),
    );
    got["value"]["n"].as_u64().unwrap()
}

#[test]
fn two_plugins_systems_each_run_once_per_tick() {
    let mut rig = linked();
    rig.ok("plugin.enable", json!({"id": NATIVE_ID}));
    rig.ok("plugin.enable", json!({"id": TALLY}));
    let greeter = greet(&mut rig, "Ada");
    let spawned = rig.ok(
        "entity.spawn",
        json!({"components": {"acme.tally.Tally": {"n": 0}}}),
    );
    let tallied = spawned["id"].as_str().unwrap().to_owned();
    rig.ok("sim.step", json!({"ticks": 1}));
    assert_eq!(
        count(&mut rig, &greeter, "play"),
        1,
        "hello-native: one step"
    );
    assert_eq!(tally(&mut rig, &tallied), 10, "acme.tally: one step");
    rig.ok("sim.step", json!({"ticks": 2}));
    assert_eq!(count(&mut rig, &greeter, "play"), 3);
    assert_eq!(tally(&mut rig, &tallied), 30);
}

#[test]
fn a_refused_method_leaves_none_of_the_plugins_methods() {
    let mut rig = linked();
    rig.ok("plugin.enable", json!({"id": OTHER_CLASH}));
    assert!(rig.has_method("clash.second"));
    let err = rig.call("plugin.enable", json!({"id": CLASH})).unwrap_err();
    assert!(err.message.contains("clash.second"), "{err:?}");
    assert!(
        !rig.has_method("clash.first"),
        "its first method was rolled back"
    );
    assert!(
        rig.has_method("clash.second"),
        "the other plugin's method stays"
    );
    assert!(
        rig.toml().contains(&format!(
            "\"{CLASH}\" = {{ path = \"plugins/{CLASH}\", enabled = false }}"
        )),
        "nothing was written: {}",
        rig.toml()
    );
}

#[test]
fn plugin_methods_keep_their_declared_mutability() {
    let mut rig = linked();
    rig.ok("plugin.enable", json!({"id": NATIVE_ID}));
    rig.ok("plugin.enable", json!({"id": TALLY}));
    let mutates = |rig: &Rig, name: &str| rig.engine.methods().lookup(name).unwrap().mutates();
    assert!(mutates(&rig, "hello-native.greet"));
    assert!(!mutates(&rig, "tally.peek"));
    assert_eq!(rig.ok("tally.peek", json!({})), json!("peek"));
}

/// An importer for `.stubx` files that is never called here.
struct StubImporter;

impl concordia_assets::Importer for StubImporter {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "stubx"
    }

    fn version(&self) -> u32 {
        1
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["stubx"]
    }

    fn default_settings(&self) -> Value {
        json!({})
    }

    fn import(
        &self,
        _input: concordia_assets::ImportInput<'_>,
    ) -> Result<concordia_assets::ImportOutput, concordia_assets::AssetError> {
        unreachable!("never imported here")
    }
}

/// A gen provider with the built-in `sfx` id, which it shadows while loaded.
struct ShadowSfx;

impl concordia_gen::ContentProvider for ShadowSfx {
    fn id(&self) -> &str {
        "sfx"
    }

    fn kind(&self) -> concordia_gen::GenKind {
        concordia_gen::GenKind::sfx
    }

    fn version(&self) -> u32 {
        1
    }

    fn extensions(&self) -> Vec<&str> {
        vec!["wav"]
    }

    fn request_schema(&self) -> Value {
        json!({"type": "object"})
    }

    fn generate(
        &self,
        _request: &Value,
        _seed: u64,
        _ctx: &concordia_gen::GenContext<'_>,
    ) -> Result<concordia_gen::Generated, concordia_gen::GenError> {
        unreachable!("never generated here")
    }
}

fn importers(rig: &Rig) -> Vec<Arc<dyn concordia_assets::Importer>> {
    let db = rig.engine.state::<concordia_assets::AssetDb>().unwrap();
    db.importers().to_vec()
}

fn sfx(rig: &Rig) -> Arc<dyn concordia_gen::ContentProvider> {
    let registry = rig
        .engine
        .state::<concordia_gen::ProviderRegistry>()
        .unwrap();
    Arc::clone(registry.get("sfx").unwrap())
}

#[test]
fn linked_importers_and_providers_register_first_and_leave_by_instance() {
    let importer: Arc<dyn concordia_assets::Importer> = Arc::new(StubImporter);
    let provider: Arc<dyn concordia_gen::ContentProvider> = Arc::new(ShadowSfx);
    let linked = concordia_evolve::LinkedPlugin {
        importers: vec![Arc::clone(&importer)],
        providers: vec![Arc::clone(&provider)],
        ..concordia_evolve::LinkedPlugin::new(Box::new(Methods(&[])))
    };
    let mut rig =
        rig_with(|copies| NativeHost::new(copies).link(PluginId::new(INPROC).unwrap(), linked));
    let before = importers(&rig);
    let built_in = sfx(&rig);
    assert!(!Arc::ptr_eq(&built_in, &provider));

    rig.ok("plugin.enable", json!({"id": INPROC}));
    let during = importers(&rig);
    assert!(
        Arc::ptr_eq(&during[0], &importer),
        "the plugin's instance, first"
    );
    assert_eq!(during.len(), before.len() + 1);
    assert!(
        Arc::ptr_eq(&sfx(&rig), &provider),
        "the plugin's provider serves sfx"
    );

    rig.ok("plugin.disable", json!({"id": INPROC}));
    let after = importers(&rig);
    assert!(!after.iter().any(|i| Arc::ptr_eq(i, &importer)));
    assert_eq!(after.len(), before.len());
    assert!(Arc::ptr_eq(&sfx(&rig), &built_in), "the built-in is back");
}

/// A linked plugin serving only `providers`.
fn serving(
    providers: &[&Arc<dyn concordia_gen::ContentProvider>],
) -> concordia_evolve::LinkedPlugin {
    concordia_evolve::LinkedPlugin {
        providers: providers.iter().map(|p| Arc::clone(p)).collect(),
        ..concordia_evolve::LinkedPlugin::new(Box::new(Methods(&[])))
    }
}

/// [`INPROC`] and [`INPROC_TWO`] linked with `one` and `two`.
fn two_linked(one: concordia_evolve::LinkedPlugin, two: concordia_evolve::LinkedPlugin) -> Rig {
    let id = |text: &str| PluginId::new(text).unwrap();
    rig_with(|copies| {
        NativeHost::new(copies)
            .link(id(INPROC), one)
            .link(id(INPROC_TWO), two)
    })
}

#[test]
fn a_disabled_plugins_provider_never_comes_back() {
    let first: Arc<dyn concordia_gen::ContentProvider> = Arc::new(ShadowSfx);
    let second: Arc<dyn concordia_gen::ContentProvider> = Arc::new(ShadowSfx);
    let mut rig = two_linked(serving(&[&first]), serving(&[&second]));
    let built_in = sfx(&rig);
    rig.ok("plugin.enable", json!({"id": INPROC}));
    rig.ok("plugin.enable", json!({"id": INPROC_TWO}));
    assert!(Arc::ptr_eq(&sfx(&rig), &second), "the newer one serves");

    rig.ok("plugin.disable", json!({"id": INPROC}));
    assert!(Arc::ptr_eq(&sfx(&rig), &second), "still the enabled one");
    rig.ok("plugin.disable", json!({"id": INPROC_TWO}));
    assert!(
        Arc::ptr_eq(&sfx(&rig), &built_in),
        "the built-in, not the disabled plugin's provider"
    );
}

#[test]
fn a_provider_already_registered_is_not_recorded_as_shadowed() {
    let shared: Arc<dyn concordia_gen::ContentProvider> = Arc::new(ShadowSfx);
    let mut rig = two_linked(serving(&[&shared]), serving(&[&shared]));
    rig.ok("plugin.enable", json!({"id": INPROC}));
    rig.ok("plugin.enable", json!({"id": INPROC_TWO}));
    rig.ok("plugin.disable", json!({"id": INPROC_TWO}));
    let registry = rig
        .engine
        .state::<concordia_gen::ProviderRegistry>()
        .unwrap();
    assert!(
        registry.get("sfx").is_none(),
        "the shared instance is removed, not restored as its own shadow"
    );
}

/// A first-party plugin's manifest (only `evolve.toml` in its folder).
const FIRST_PARTY_ID: &str = "concordia.thing";
const FIRST_PARTY_MANIFEST: &str = "[plugin]\nid = \"concordia.thing\"\nversion = \"0.1.0\"\nconcordia = \">=0.0.0\"\nevolve_api = \"^0.1\"\nlicense = \"MIT\"\ndescription = \"A first-party thing.\"\n\n[[module]]\nkind = \"native\"\npath = \"linked/thing\"\ntargets = [\"runtime\"]\n";

/// A project with [`FIRST_PARTY_ID`] enabled and approved by the engine, and an engine whose
/// plugins module accepts `first_party`.
fn first_party_rig(first_party: concordia_evolve::FirstParty) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "concordia.toml", "[project]\nname = \"p\"\n");
    write(
        dir.path(),
        &format!("plugins/{FIRST_PARTY_ID}/evolve.toml"),
        FIRST_PARTY_MANIFEST,
    );
    let catalogue = concordia_evolve::FirstParty::default()
        .with(FIRST_PARTY_MANIFEST)
        .unwrap();
    let mut project = concordia_evolve::PluginProject::open(dir.path())
        .unwrap()
        .with_first_party(catalogue);
    let folder = dir.path().join("plugins").join(FIRST_PARTY_ID);
    let source = project.path_source(&folder).unwrap();
    project.add(source, None).unwrap();
    let id = PluginId::new(FIRST_PARTY_ID).unwrap();
    project
        .approve_first_party(&id, "2026-12-06T12:00:00Z")
        .unwrap();
    project.save().unwrap();
    let host = NativeHost::new(dir.path().join(".concordia/plugin-copies"))
        .link(id, Box::new(Methods(&[])));
    let setup = Setup {
        native: Some(Arc::new(host)),
        first_party,
        ..Setup::default()
    };
    Rig::build(dir, setup)
}

/// The first-party plugin's `plugin.list` row and whether `plugin.check` names it.
fn first_party_status(rig: &mut Rig) -> (Value, bool) {
    let list = rig.ok("plugin.list", json!({}));
    let row = list["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == FIRST_PARTY_ID)
        .cloned()
        .unwrap_or_else(|| panic!("{list}"));
    let check = rig.ok("plugin.check", json!({}));
    (row, check["problems"].to_string().contains(FIRST_PARTY_ID))
}

#[test]
fn the_plugins_module_accepts_engine_approvals_only_for_its_first_party_set() {
    let catalogue = concordia_evolve::FirstParty::default()
        .with(FIRST_PARTY_MANIFEST)
        .unwrap();
    let mut rig = first_party_rig(catalogue);
    let (row, flagged) = first_party_status(&mut rig);
    assert_eq!(row["loaded"], true, "{row}");
    assert_eq!(row["approval"], "approved", "{row}");
    assert!(!flagged, "plugin.check accepts it");
    let lock = std::fs::read_to_string(rig.dir.path().join("evolve.lock")).unwrap();
    assert!(
        lock.contains(concordia_evolve::FIRST_PARTY_APPROVER),
        "{lock}"
    );

    let mut rig = first_party_rig(concordia_evolve::FirstParty::default());
    let (row, flagged) = first_party_status(&mut rig);
    assert_eq!(row["approval"], "needs_approval", "{row}");
    assert_eq!(row["reason"], "not_first_party", "{row}");
    assert!(flagged, "plugin.check reports it");
}
