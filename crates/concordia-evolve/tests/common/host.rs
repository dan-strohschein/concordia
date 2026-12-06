//! A static (linked) host for the tests: plugin objects compiled into the test binary.
//! TODO(6.5b): replace with 6.3's `NativeHost::link` once it is on main.

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, DynMethodInfo, Engine, MethodRegistry};
use concordia_core::id::SessionId;
use concordia_evolve::{LoadedPlugin, ModuleKind, PluginCalls, PluginHost, PluginSpec, ReloadCtx};
use concordia_evolve_api::{
    GenDesc, HostApi, ImportedArtifact, ImportedAsset, ImporterDesc, MethodDesc, Plugin,
    PluginDesc, PluginError, RegisterError, Registrar,
};
use concordia_reflect::{Reflect, TypeRegistry};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A greeter.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "acme.hello.Greeter", default)]
pub struct Greeter {
    /// What it says.
    pub greeting: String,
    /// How often it said it.
    pub count: u32,
}

/// `hello.greet` params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GreetParams {
    /// The new greeter's name.
    pub name: String,
}

/// The test plugin `acme.hello`.
#[derive(Default)]
pub struct Hello;

impl Plugin for Hello {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(concordia_script_guest::describe_type::<Greeter>())?;
        r.importer(ImporterDesc {
            name: super::IMPORTER.into(),
            version: 1,
            extensions: vec!["greet".into()],
        })?;
        r.gen_provider(GenDesc {
            id: super::PROVIDER.into(),
            kind: "texture".into(),
            extensions: vec!["greet".into()],
            request_schema: json!({
                "type": "object",
                "properties": {"words": {"type": "integer", "minimum": 1}},
                "additionalProperties": false
            }),
            procedural: true,
        })?;
        r.method(
            MethodDesc::new("greet", "Spawn a greeter named `name`.")
                .mutating()
                .params::<GreetParams>(),
            |params, host| {
                let name = params["name"].as_str().unwrap_or("greeter");
                host.invoke(
                    "entity.spawn",
                    json!({"components": {
                        "Name": name,
                        "acme.hello.Greeter": {"greeting": "hello", "count": 0},
                    }}),
                )
            },
        )
    }
}

/// Links plugins by id.
#[derive(Debug, Default)]
pub struct LinkedHost {
    plugins: BTreeMap<String, fn() -> Box<dyn Plugin>>,
}

impl LinkedHost {
    pub fn hello() -> Self {
        let mut plugins: BTreeMap<String, fn() -> Box<dyn Plugin>> = BTreeMap::new();
        plugins.insert("acme.hello".into(), || Box::new(Hello));
        Self { plugins }
    }
}

struct Linked {
    desc: PluginDesc,
    registrar: Arc<Registrar>,
}

impl PluginHost for LinkedHost {
    fn kind(&self) -> ModuleKind {
        ModuleKind::Native
    }

    fn load(
        &self,
        plugin: &PluginSpec<'_>,
        registry: &mut TypeRegistry,
    ) -> Result<Box<dyn LoadedPlugin>, ApiError> {
        let make = self.plugins.get(plugin.id.as_str()).ok_or_else(|| {
            ApiError::new(
                ApiErrorKind::ScriptFailed,
                format!("{} not linked", plugin.id),
            )
        })?;
        let registrar = Registrar::load(plugin.id.clone(), make().as_ref())
            .map_err(|e| ApiError::new(ApiErrorKind::ScriptFailed, e.to_string()))?;
        let desc = registrar.desc().clone();
        if registry.get_by_name(super::COMPONENT).is_none() {
            concordia_script::register_module(registry, &desc.module)
                .map_err(|e| ApiError::new(ApiErrorKind::ScriptFailed, e.to_string()))?;
        }
        Ok(Box::new(Linked {
            desc,
            registrar: Arc::new(registrar),
        }))
    }

    fn reload(
        &self,
        _: &mut dyn LoadedPlugin,
        _: &PluginSpec<'_>,
        _: ReloadCtx<'_>,
    ) -> Result<(), ApiError> {
        Ok(())
    }
}

impl LoadedPlugin for Linked {
    fn desc(&self) -> &PluginDesc {
        &self.desc
    }

    fn register_methods(&self, methods: &MethodRegistry) -> Result<Vec<String>, ApiError> {
        let owner = self.desc.id.to_string();
        for decl in &self.desc.methods {
            let (registrar, name, id) = (
                Arc::clone(&self.registrar),
                decl.name.clone(),
                owner.clone(),
            );
            let invoke = Arc::new(
                move |engine: &mut Engine, ctx: &concordia_api::CallCtx, p: Value| {
                    let mut host = TestHost {
                        engine,
                        session: ctx.session,
                        actor: format!("plugin:{id}"),
                    };
                    registrar
                        .call(&name, &p, &mut host)
                        .map_err(|e| ApiError::new(ApiErrorKind::ScriptFailed, e.to_string()))
                },
            );
            let mut info = DynMethodInfo::new(&decl.name, &decl.desc.description, invoke);
            info.mutates = decl.desc.mutates;
            info.params_schema = decl.desc.params_schema.clone();
            info.result_schema = decl.desc.result_schema.clone();
            if let Err(e) = methods.register_dyn(&owner, info) {
                methods.remove_owner(&owner);
                return Err(e);
            }
        }
        Ok(self.desc.methods.iter().map(|m| m.name.clone()).collect())
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn extensions(&self) -> Option<Arc<dyn PluginCalls>> {
        Some(Arc::new(HelloCalls))
    }
}

/// `hello.text` imports a `.greet` file as its upper-cased text; `hello.words` writes `words`
/// greetings chosen by the seed.
struct HelloCalls;

impl PluginCalls for HelloCalls {
    fn import_asset(
        &self,
        importer: &str,
        _path: &str,
        bytes: &[u8],
        _settings: &Value,
    ) -> Result<ImportedAsset, PluginError> {
        assert_eq!(importer, super::IMPORTER);
        let text = String::from_utf8_lossy(bytes).to_uppercase();
        Ok(ImportedAsset {
            artifacts: vec![ImportedArtifact {
                path: String::new(),
                kind: "texture".into(),
                bytes: text.into_bytes(),
            }],
            notes: vec!["upper-cased".into()],
        })
    }

    fn generate(&self, provider: &str, request: &Value, seed: u64) -> Result<Vec<u8>, PluginError> {
        assert_eq!(provider, super::PROVIDER);
        let words = request["words"]
            .as_u64()
            .ok_or_else(|| PluginError::InvalidParams("words must be a number".into()))?;
        let pick = ["hello", "hi", "hey"];
        Ok((0..words)
            .map(|i| pick[((seed + i) % 3) as usize])
            .collect::<Vec<_>>()
            .join(" ")
            .into_bytes())
    }
}

struct TestHost<'a> {
    engine: &'a mut Engine,
    session: SessionId,
    actor: String,
}

impl HostApi for TestHost<'_> {
    fn invoke(&mut self, method: &str, mut params: Value) -> Result<Value, PluginError> {
        let mutates = self
            .engine
            .methods()
            .lookup(method)
            .is_some_and(|m| m.mutates());
        if mutates {
            params["actor"] = json!(self.actor);
        }
        self.engine
            .call(self.session, method, params)
            .map_err(|e| PluginError::Failed(e.message))
    }

    fn log(&mut self, _: &str) {}
}
