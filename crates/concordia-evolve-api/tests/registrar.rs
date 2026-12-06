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
    let err = r.call("demo.ping", &json!([1]), &mut host).unwrap_err();
    assert!(matches!(err, PluginError::InvalidParams(_)), "{err:?}");
}

#[derive(Default)]
struct Everything;

impl Plugin for Everything {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Spin>())?;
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
