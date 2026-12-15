//! M21 21.46 (ADR-0481): a module's types register in any declaration order; a module that
//! fails leaves no types behind, and its failure is the cause of the errors it causes, over
//! every Engine API request.

use std::sync::Arc;

use concordia_api::{ApiErrorKind, Engine, EngineConfig};
use concordia_core::id::SessionId;
use concordia_reflect::Reflect;
use concordia_script_guest::{Module, ModuleDesc, RunCtx, describe_type};
use concordia_scripting::{ScriptsConfig, ScriptsModule};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "fwd.Loom", default)]
struct Loom {
    threads: u32,
}

/// Names `fwd.Loom`, declared after it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "fwd.Action", default)]
struct Action {
    loom: Loom,
    chain: Vec<Loom>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "fwd.Boot", default)]
struct FwdBoot {
    action: Action,
}

/// Declares a type before the one it names.
struct Forward;

impl Module for Forward {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "fwd".into(),
            version: 1,
            types: vec![describe_type::<Action>(), describe_type::<Loom>()],
            components: vec![describe_type::<FwdBoot>()],
            ..Default::default()
        }
    }

    fn run(_: &str, _: &mut RunCtx<'_>) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "brk.Fine", default)]
struct Fine {
    n: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "brk.Missing", default)]
struct Missing {
    n: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "brk.Uses", default)]
struct Uses {
    missing: Missing,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "brk.Boot", default)]
struct BrkBoot {
    fine: Fine,
}

/// Names `brk.Missing`, which it never describes; `brk.Fine` registers before the failure.
struct Broken;

impl Module for Broken {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "brk".into(),
            version: 1,
            types: vec![describe_type::<Fine>(), describe_type::<Uses>()],
            components: vec![describe_type::<BrkBoot>()],
            ..Default::default()
        }
    }

    fn run(_: &str, _: &mut RunCtx<'_>) -> Result<(), String> {
        Ok(())
    }
}

/// An engine running linked modules, with a session and a new scene.
struct Rig {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Rig {
    fn new(link: impl FnOnce(ScriptsModule) -> ScriptsModule) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let module = link(ScriptsModule::new(ScriptsConfig::for_project(
            dir.path(),
            3,
        )));
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(3);
        config.journal.sync = false;
        config.modules = vec![Arc::new(module)];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut rig = Self {
            _dir: dir,
            engine,
            session,
        };
        rig.call(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        )
        .unwrap();
        rig.call(
            "scene.new",
            json!({"path": "scenes/t.scene.ron", "name": "T"}),
        )
        .unwrap();
        rig
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }
}

#[test]
fn a_type_naming_one_declared_later_loads() {
    let mut rig = Rig::new(|m| m.link::<Forward>());
    assert!(
        rig.engine.load_errors().is_empty(),
        "{:?}",
        rig.engine.load_errors()
    );
    let boot = json!({"action": {"loom": {"threads": 3}, "chain": [{"threads": 1}]}});
    let spawned = rig
        .call("entity.spawn", json!({"components": {"fwd.Boot": boot}}))
        .unwrap();
    let got = rig
        .call(
            "component.get",
            json!({"entity": spawned["id"], "component": "fwd.Boot"}),
        )
        .unwrap();
    assert_eq!(got["value"], boot);
}

#[test]
fn a_failed_module_leaves_no_types_and_is_the_cause_of_its_symptoms() {
    let mut rig = Rig::new(|m| m.link::<Broken>().link::<Forward>());
    let failures = rig.engine.load_errors();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].contains("brk") && failures[0].contains("\"brk.Missing\""),
        "names the module and the missing type: {failures:?}"
    );
    // The good module still loads.
    rig.call("schema.get", json!({"name": "fwd.Boot"})).unwrap();
    // Nothing of the failed one stays registered, so no schema lists a stale type.
    for name in ["brk.Fine", "brk.Uses", "brk.Boot"] {
        assert!(
            rig.call("schema.get", json!({"name": name})).is_err(),
            "{name} is gone"
        );
    }
    let index = rig.call("schema.get", json!({})).unwrap();
    assert!(!index.to_string().contains("brk."), "{index}");

    // The later symptom carries the cause.
    let e = rig
        .call(
            "entity.spawn",
            json!({"components": {"brk.Boot": {"fine": {"n": 1}}}}),
        )
        .unwrap_err();
    assert!(e.message.contains("brk.Boot"), "{e:?}");
    assert!(
        e.message.contains("a module failed to load") && e.message.contains("brk.Missing"),
        "{e:?}"
    );
    assert_eq!(e.data.extra["load_errors"], json!(failures), "{e:?}");
    assert!(e.data.suggestions[0].contains("script.reload"), "{e:?}");

    // Errors a failed module can't explain are left alone.
    let e = rig
        .call("entity.get", json!({"entity": "nope"}))
        .unwrap_err();
    assert_ne!(e.kind, ApiErrorKind::ScriptFailed);
    assert!(!e.message.contains("failed to load"), "{e:?}");
    assert!(e.data.extra.get("load_errors").is_none(), "{e:?}");
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "cyc.B", default)]
struct CycB {
    n: u32,
}

/// Describes `cyc.A` naming `cyc.B` and `cyc.B` naming `cyc.A` (a dynamic cycle).
struct Cyclic;

impl Module for Cyclic {
    fn describe() -> ModuleDesc {
        let mut a = describe_type::<CycB>();
        a.name = "cyc.A".into();
        let mut b: concordia_reflect::TypeDesc = serde_json::from_value(json!({
            "name": "cyc.B",
            "shape": {"Struct": {"fields": [
                {"name": "a", "ty": {"Structural": {"List": {"Named": "cyc.A"}}}},
            ], "deny_unknown": false}},
        }))
        .unwrap();
        b.docs = "names A".into();
        let concordia_reflect::ShapeDesc::Struct { fields, .. } = &mut a.shape else {
            unreachable!("a struct")
        };
        fields[0].ty = concordia_reflect::TypeRefDesc::Named("cyc.B".into());
        ModuleDesc {
            name: "cyc".into(),
            version: 1,
            types: vec![a, b],
            ..Default::default()
        }
    }

    fn run(_: &str, _: &mut RunCtx<'_>) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn a_cycle_fails_the_module_naming_it() {
    let rig = Rig::new(|m| m.link::<Cyclic>());
    let failures = rig.engine.load_errors();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].contains("cyc.A -> cyc.B -> cyc.A"),
        "{failures:?}"
    );
}
