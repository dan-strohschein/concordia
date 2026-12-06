//! The Registrar: namespacing, reserved points, descriptors and dispatch (M6 6.2b).

use concordia_evolve_api::{
    HostApi, MethodDesc, Phase, Plugin, PluginDesc, PluginError, PluginId, RESERVED_BACKLOG_ROW,
    RegisterError, Registrar,
};
use concordia_reflect::Reflect;
use concordia_script_guest::{describe_type, processor};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A test component.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "acme.demo.Spin", default)]
struct Spin {
    /// Degrees per second.
    rate: f32,
}

/// A component without the plugin's namespace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Spin", default)]
struct BareSpin {
    /// Degrees per second.
    rate: f32,
}

/// A test resource.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "acme.demo.Gauge", default)]
struct Gauge {
    /// A level.
    level: f32,
}

/// `demo.ping` params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
struct PingParams {
    /// A number.
    n: u32,
}

/// `demo.ping` result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
struct PingResult {
    /// The number plus one.
    n: u32,
}

fn id() -> PluginId {
    PluginId::new("acme.demo").unwrap()
}

fn registrar() -> Registrar {
    Registrar::new(id())
}

/// Records host calls and answers each with `{"ok": true}`.
#[derive(Default)]
struct FakeHost {
    calls: Vec<(String, Value)>,
    logs: Vec<String>,
}

impl HostApi for FakeHost {
    fn invoke(&mut self, method: &str, params: Value) -> Result<Value, PluginError> {
        self.calls.push((method.to_owned(), params));
        Ok(json!({"ok": true}))
    }

    fn log(&mut self, message: &str) {
        self.logs.push(message.to_owned());
    }
}

#[test]
fn registration_is_namespaced_by_plugin_id() {
    let mut r = registrar();
    r.component(describe_type::<Spin>()).unwrap();
    let err = r.component(describe_type::<BareSpin>()).unwrap_err();
    assert!(
        matches!(&err, RegisterError::Namespace { expected, .. } if expected == "acme.demo."),
        "{err:?}"
    );
    assert!(err.to_string().contains("acme.demo."), "{err}");

    let err = r.resource(describe_type::<BareSpin>()).unwrap_err();
    assert!(
        matches!(
            err,
            RegisterError::Namespace {
                what: "resource",
                ..
            }
        ),
        "{err:?}"
    );

    r.system(processor("acme.demo.spin", Phase::PostPhysics).build())
        .unwrap();
    let err = r
        .system(processor("spin", Phase::PostPhysics).build())
        .unwrap_err();
    assert!(
        matches!(err, RegisterError::Namespace { what: "system", .. }),
        "{err:?}"
    );
    let err = r
        .system(
            processor("acme.demo.late", Phase::FrameEnd)
                .after("spin")
                .build(),
        )
        .unwrap_err();
    assert!(err.to_string().contains("namespaced"), "{err}");

    r.method(MethodDesc::new("ping", "Answers."), |_, _| Ok(json!({})))
        .unwrap();
    assert_eq!(r.desc().methods[0].name, "demo.ping");
    let err = r
        .method(MethodDesc::new("Ping.Pong", "Bad verb."), |_, _| {
            Ok(json!({}))
        })
        .unwrap_err();
    assert!(
        matches!(err, RegisterError::Invalid { what: "method", .. }),
        "{err:?}"
    );

    assert_eq!(r.desc().module.name, "acme.demo");
    assert_eq!(r.desc().module.components[0].name, "acme.demo.Spin");
}

#[test]
fn duplicate_names_within_a_plugin_are_errors() {
    let mut r = registrar();
    r.component(describe_type::<Spin>()).unwrap();
    let err = r.resource(describe_type::<Spin>()).unwrap_err();
    assert!(matches!(err, RegisterError::Duplicate { .. }), "{err:?}");
    r.method(MethodDesc::new("ping", "Answers."), |_, _| Ok(json!({})))
        .unwrap();
    let err = r
        .method(MethodDesc::new("ping", "Again."), |_, _| Ok(json!({})))
        .unwrap_err();
    assert!(err.to_string().contains("demo.ping"), "{err}");

    // A resource first, then a component of the same name: resources share the type namespace.
    let mut r = registrar();
    r.resource(describe_type::<Gauge>()).unwrap();
    let err = r.component(describe_type::<Gauge>()).unwrap_err();
    assert!(
        matches!(&err, RegisterError::Duplicate { what: "component", name } if name == "acme.demo.Gauge"),
        "{err:?}"
    );
}

#[test]
fn a_gen_provider_with_a_bad_extension_is_refused() {
    let gen_desc = |extensions: Vec<String>| concordia_evolve_api::GenDesc {
        id: "acme.demo.noise".into(),
        kind: "texture".into(),
        extensions,
        request_schema: json!({"type": "object"}),
        procedural: true,
        version: None,
    };
    for bad in [vec![], vec!["PNG".to_owned()], vec![".png".to_owned()]] {
        let err = registrar().gen_provider(gen_desc(bad.clone())).unwrap_err();
        assert!(
            matches!(
                err,
                RegisterError::Invalid {
                    what: "gen provider",
                    ..
                }
            ),
            "{bad:?}: {err:?}"
        );
    }
    registrar()
        .gen_provider(gen_desc(vec!["png".into()]))
        .unwrap();
}

/// Registers a system that names one component twice, which only `ModuleDesc::validate` refuses.
struct TwiceNamed;

impl Plugin for TwiceNamed {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Spin>())?;
        r.system(
            processor("acme.demo.spin", Phase::PostPhysics)
                .reads::<Spin>()
                .writes::<Spin>()
                .build(),
        )
    }
}

#[test]
fn load_refuses_a_module_the_protocol_refuses() {
    let Err(err) = Registrar::load(id(), &TwiceNamed) else {
        panic!("a system naming a component twice is refused")
    };
    assert!(matches!(err, RegisterError::Protocol(_)), "{err:?}");
    assert!(err.to_string().contains("twice"), "{err}");
}

#[test]
fn reserved_points_are_refused_with_the_backlog_pointer() {
    let mut r = registrar();
    for (point, err) in [
        (
            "editor_panel",
            r.editor_panel("acme.demo.panel").unwrap_err(),
        ),
        ("render_pass", r.render_pass("acme.demo.pass").unwrap_err()),
    ] {
        assert_eq!(err, RegisterError::Reserved { point });
        let message = err.to_string();
        for needle in [
            point,
            RESERVED_BACKLOG_ROW,
            "plans/later-backlog.md",
            "ADR-0140",
        ] {
            assert!(message.contains(needle), "{needle}: {message}");
        }
    }
}

#[test]
fn method_schemas_are_generated_from_reflection() {
    let mut r = registrar();
    let desc = MethodDesc::new("ping", "Answers with n + 1.")
        .params::<PingParams>()
        .result::<PingResult>();
    r.method(desc, |_, _| Ok(json!({}))).unwrap();
    let method = &r.desc().methods[0].desc;
    assert_eq!(
        method.params_schema,
        concordia_reflect::schema_for(PingParams::type_info())
    );
    assert_eq!(method.params_schema["type"], "object");
    assert_eq!(method.result_schema["properties"]["n"]["type"], "integer");
    let err = r
        .method(
            MethodDesc {
                params_schema: json!({"type": "string"}),
                ..MethodDesc::new("bad", "A string schema.")
            },
            |_, _| Ok(json!({})),
        )
        .unwrap_err();
    assert!(err.to_string().contains("params_schema"), "{err}");
}

#[test]
fn methods_dispatch_through_the_host_api() {
    let mut r = registrar();
    r.method(
        MethodDesc::new("ping", "Answers.").mutating(),
        |params, host| {
            host.log("ping");
            let n = params["n"]
                .as_u64()
                .ok_or_else(|| PluginError::InvalidParams("n must be a number".into()))?;
            host.invoke("scene.info", json!({}))?;
            Ok(json!({ "n": n + 1 }))
        },
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert_eq!(
        r.call("demo.ping", &json!({"n": 1}), &mut host).unwrap(),
        json!({"n": 2})
    );
    assert_eq!(host.calls, vec![("scene.info".to_owned(), json!({}))]);
    assert_eq!(host.logs, ["ping"]);

    let err = r.call("demo.pong", &json!({}), &mut host).unwrap_err();
    assert!(matches!(err, PluginError::MethodNotFound { .. }), "{err:?}");

    // Non-object params are refused before the handler runs.
    for bad in [json!([1]), json!(null), json!(3), json!("n")] {
        let err = r.call("demo.ping", &bad, &mut host).unwrap_err();
        assert_eq!(
            err,
            PluginError::InvalidParams("demo.ping takes a JSON object".into()),
            "{bad}"
        );
    }
    assert_eq!(host.logs, ["ping"], "the handler never ran for bad params");
}

#[derive(Default)]
struct Everything;

impl Plugin for Everything {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Spin>())?;
        r.resource(describe_type::<Gauge>())?;
        r.system(
            processor("acme.demo.spin", Phase::PostPhysics)
                .writes::<Spin>()
                .build(),
        )?;
        r.method(
            MethodDesc::new("ping", "Answers.").params::<PingParams>(),
            |_, _| Ok(json!({})),
        )?;
        r.importer(concordia_evolve_api::ImporterDesc {
            name: "acme.demo.obj".into(),
            version: 1,
            extensions: vec!["obj".into()],
        })?;
        r.gen_provider(concordia_evolve_api::GenDesc {
            id: "acme.demo.noise".into(),
            kind: "texture".into(),
            extensions: vec!["png".into()],
            request_schema: json!({"type": "object"}),
            procedural: true,
            version: None,
        })?;
        r.studio_role("spinner", "# Spinner\nSpins things.")?;
        r.studio_skill("spin-up", "Spin it up.")?;
        Ok(())
    }
}

concordia_evolve_api::export_plugin!(Everything);

#[test]
fn plugin_desc_roundtrips_through_json() {
    let r = Registrar::load(id(), plugin().as_ref()).unwrap();
    let desc = r.desc().clone();
    assert_eq!(desc.evolve_api, concordia_evolve_api::EVOLVE_API_VERSION);
    assert_eq!(desc.importers.len(), 1);
    assert_eq!(desc.gen_providers.len(), 1);
    assert_eq!(desc.studio_roles[0].name, "spinner");
    let text = desc.to_json();
    assert_eq!(PluginDesc::from_json(&text).unwrap(), desc);

    // A descriptor from a guest is checked like one built here.
    let tampered = text.replace("\"acme.demo.Spin\"", "\"Spin\"");
    let err = PluginDesc::from_json(&tampered).unwrap_err();
    assert!(matches!(err, RegisterError::Namespace { .. }), "{err:?}");
    let renamed = text.replace("\"demo.ping\"", "\"other.ping\"");
    assert!(PluginDesc::from_json(&renamed).is_err());
}

#[test]
fn call_with_an_unknown_verb_is_method_not_found() {
    let mut host = FakeHost::default();
    let mut r = registrar();
    let not_found = |method: &str| PluginError::MethodNotFound {
        plugin: "acme.demo".into(),
        method: method.into(),
    };
    assert_eq!(
        r.call("demo.ping", &json!({}), &mut host).unwrap_err(),
        not_found("demo.ping")
    );
    r.method(MethodDesc::new("ping", "Answers."), |_, _| Ok(json!({})))
        .unwrap();
    assert_eq!(
        r.call("demo.pong", &json!({}), &mut host).unwrap_err(),
        not_found("demo.pong")
    );
    assert_eq!(
        r.call("ping", &json!({}), &mut host).unwrap_err(),
        not_found("ping"),
        "a bare verb is not the method name"
    );
    assert!(host.calls.is_empty());
}

/// A tampering case: what it is, the edit, and the expected `RegisterError` variant.
type Case = (&'static str, Box<dyn FnOnce(&mut Value)>, &'static str);

/// `Everything`'s descriptor as JSON, changed by `edit`, then parsed back.
fn tampered(edit: impl FnOnce(&mut Value)) -> Result<PluginDesc, RegisterError> {
    let desc = Registrar::load(id(), &Everything).unwrap().desc().clone();
    let mut value = serde_json::to_value(&desc).unwrap();
    edit(&mut value);
    PluginDesc::from_json(&value.to_string())
}

#[test]
fn tampered_descriptors_are_refused() {
    assert!(
        tampered(|_| {}).is_ok(),
        "the untouched descriptor is valid"
    );
    let cases: Vec<Case> = vec![
        (
            "processor without the namespace",
            Box::new(|v| v["module"]["processors"][0]["name"] = json!("spin")),
            "Namespace",
        ),
        (
            "processor ordered after an unnamespaced name",
            Box::new(|v| v["module"]["processors"][0]["after"] = json!(["spin"])),
            "Invalid",
        ),
        (
            "processor twice",
            Box::new(|v| {
                let p = v["module"]["processors"][0].clone();
                v["module"]["processors"].as_array_mut().unwrap().push(p);
            }),
            "Duplicate",
        ),
        (
            "processor naming a component twice (the module check)",
            Box::new(|v| v["module"]["processors"][0]["reads"] = json!(["acme.demo.Spin"])),
            "Protocol",
        ),
        (
            "trait without components (the module check)",
            Box::new(|v| {
                v["module"]["traits"] = json!([{"name": "acme.demo.Empty", "docs": "", "components": [], "requires": []}]);
            }),
            "Protocol",
        ),
        (
            "resource without the namespace",
            Box::new(|v| v["resources"][0]["name"] = json!("Gauge")),
            "Namespace",
        ),
        (
            "resource named like a component",
            Box::new(|v| v["resources"][0]["name"] = json!("acme.demo.Spin")),
            "Duplicate",
        ),
        (
            "helper type without the namespace",
            Box::new(|v| {
                let mut t = v["resources"][0].clone();
                t["name"] = json!("Helper");
                v["module"]["types"] = json!([t]);
            }),
            "Namespace",
        ),
        (
            "signal without the namespace",
            Box::new(|v| {
                let mut t = v["resources"][0].clone();
                t["name"] = json!("Ping");
                v["module"]["signals"] = json!([t]);
            }),
            "Namespace",
        ),
        (
            "method with a bad verb",
            Box::new(|v| {
                v["methods"][0]["verb"] = json!("Ping");
                v["methods"][0]["name"] = json!("demo.Ping");
            }),
            "Invalid",
        ),
        (
            "method with a string params schema",
            Box::new(|v| v["methods"][0]["params_schema"] = json!({"type": "string"})),
            "Invalid",
        ),
        (
            "method twice",
            Box::new(|v| {
                let m = v["methods"][0].clone();
                v["methods"].as_array_mut().unwrap().push(m);
            }),
            "Duplicate",
        ),
        (
            "importer with an uppercase extension",
            Box::new(|v| v["importers"][0]["extensions"] = json!(["OBJ"])),
            "Invalid",
        ),
        (
            "importer with no extensions",
            Box::new(|v| v["importers"][0]["extensions"] = json!([])),
            "Invalid",
        ),
        (
            "importer with a bad name",
            Box::new(|v| v["importers"][0]["name"] = json!("Obj Importer")),
            "Invalid",
        ),
        (
            "importer twice",
            Box::new(|v| {
                let i = v["importers"][0].clone();
                v["importers"].as_array_mut().unwrap().push(i);
            }),
            "Duplicate",
        ),
        (
            "gen provider with a bad kind",
            Box::new(|v| v["gen_providers"][0]["kind"] = json!("Big Texture")),
            "Invalid",
        ),
        (
            "gen provider with a bad id",
            Box::new(|v| v["gen_providers"][0]["id"] = json!("-noise")),
            "Invalid",
        ),
        (
            "gen provider with a non-object request schema",
            Box::new(|v| v["gen_providers"][0]["request_schema"] = json!({"type": "array"})),
            "Invalid",
        ),
        (
            "gen provider with an uppercase extension",
            Box::new(|v| v["gen_providers"][0]["extensions"] = json!(["PNG"])),
            "Invalid",
        ),
        (
            "gen provider twice",
            Box::new(|v| {
                let g = v["gen_providers"][0].clone();
                v["gen_providers"].as_array_mut().unwrap().push(g);
            }),
            "Duplicate",
        ),
        (
            "studio role with a bad name",
            Box::new(|v| v["studio_roles"][0]["name"] = json!("Spinner Role")),
            "Invalid",
        ),
        (
            "studio role with blank contents",
            Box::new(|v| v["studio_roles"][0]["contents"] = json!("  ")),
            "Invalid",
        ),
        (
            "studio skill twice",
            Box::new(|v| {
                let f = v["studio_skills"][0].clone();
                v["studio_skills"].as_array_mut().unwrap().push(f);
            }),
            "Duplicate",
        ),
        (
            "studio skill with blank contents",
            Box::new(|v| v["studio_skills"][0]["contents"] = json!("")),
            "Invalid",
        ),
        (
            "malformed plugin id",
            Box::new(|v| v["id"] = json!("acme")),
            "Invalid",
        ),
    ];
    for (case, edit, kind) in cases {
        let err = tampered(edit).expect_err(case);
        let got = format!("{err:?}");
        assert!(got.starts_with(kind), "{case}: expected {kind}, got {got}");
    }
}

#[test]
fn a_studio_role_and_skill_may_share_a_name() {
    let mut r = registrar();
    r.studio_role("spinner", "A role.").unwrap();
    r.studio_skill("spinner", "A skill.").unwrap();
    let err = r.studio_role("spinner", "Again.").unwrap_err();
    assert!(err.to_string().contains("studio role"), "{err}");
}
