//! A static (linked) host for the tests: plugin objects compiled into the test binary.
//! TODO(6.5b): replace with 6.3's `NativeHost::link` once it is on main.

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use concordia_api::{ApiError, ApiErrorKind, DynMethodInfo, Engine, MethodRegistry};
use concordia_core::id::SessionId;
use concordia_evolve::{LoadedPlugin, ModuleKind, PluginCalls, PluginHost, PluginSpec, ReloadCtx};
use concordia_evolve_api::{
    GenDesc, GeneratedFile, HostApi, ImportedArtifact, ImportedAsset, ImporterDesc, MethodDesc,
    Plugin, PluginDesc, PluginError, RegisterError, Registrar,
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
        register_hello(r, Some(super::PROVIDER_VERSION))
    }
}

/// `acme.hello` with no declared provider version (it follows the plugin's major).
#[derive(Default)]
pub struct HelloUndeclared;

impl Plugin for HelloUndeclared {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        register_hello(r, None)
    }
}

/// `acme.hello`'s registration, its provider declaring `version`.
fn register_hello(r: &mut Registrar, version: Option<u32>) -> Result<(), RegisterError> {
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
        version,
    })?;
    r.studio_role("greeter", GREETER_ROLE)?;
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

/// `acme.hello` after a reload that dropped its importer and gen provider.
#[derive(Default)]
pub struct HelloBare;

impl Plugin for HelloBare {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(concordia_script_guest::describe_type::<Greeter>())
    }
}

/// `acme.badgen`: a method, and a gen provider of a kind `gen` doesn't know.
#[derive(Default)]
pub struct BadGen;

impl Plugin for BadGen {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.method(MethodDesc::new("ping", "Pong."), |_, _| Ok(json!("pong")))?;
        r.gen_provider(GenDesc {
            id: "badgen.thing".into(),
            kind: "nope".into(),
            extensions: vec!["thing".into()],
            request_schema: json!({"type": "object"}),
            procedural: true,
            version: None,
        })
    }
}

/// `acme.texture`: a method, and a gen provider that claims the built-in id `texture`.
#[derive(Default)]
pub struct TakesTexture;

impl Plugin for TakesTexture {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.method(MethodDesc::new("ping", "Pong."), |_, _| Ok(json!("pong")))?;
        r.gen_provider(gen_desc("texture"))
    }
}

/// `acme.copy`: a gen provider with `acme.hello`'s provider id.
#[derive(Default)]
pub struct CopiesWords;

impl Plugin for CopiesWords {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.gen_provider(gen_desc(super::PROVIDER))
    }
}

/// `acme.stubby`: an importer for `.stubx` files, an extension something else imports.
#[derive(Default)]
pub struct ImportsStubx;

impl Plugin for ImportsStubx {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.method(MethodDesc::new("ping", "Pong."), |_, _| Ok(json!("pong")))?;
        r.importer(ImporterDesc {
            name: "stub".into(),
            version: 1,
            extensions: vec!["stubx".into()],
        })
    }
}

/// A texture gen provider `id` writing `.png` files.
fn gen_desc(id: &str) -> GenDesc {
    GenDesc {
        id: id.into(),
        kind: "texture".into(),
        extensions: vec!["png".into()],
        request_schema: json!({"type": "object"}),
        procedural: true,
        version: None,
    }
}

/// The greeter role `acme.hello` ships (Studio, D5).
pub const GREETER_ROLE: &str = "---\nrole: greeter\ndisplay_name: Greeter\ndescription: Greets new players with the hello plugin's tools.\nmcp_tools: [hello_greet, entity_get]\n---\n# Greeter\nGreet.\n";

/// A plugin factory.
type Make = fn() -> Box<dyn Plugin>;
/// A factory for a plugin's in-process importers (fresh instances per load or reload).
type MakeImporters = fn() -> Vec<Arc<dyn concordia_assets::Importer>>;

/// Links plugins by id: each loads as `(the id it registers under, factory)`; `reloads` gives
/// the factory a reload swaps in. Counts load attempts per id.
#[derive(Debug, Default)]
pub struct LinkedHost {
    plugins: BTreeMap<String, (String, Make)>,
    reloads: BTreeMap<String, Make>,
    importing: BTreeMap<String, MakeImporters>,
    attempts: Mutex<BTreeMap<String, usize>>,
}

impl LinkedHost {
    /// `acme.hello` only.
    pub fn hello() -> Self {
        Self::default().link(super::ID, || Box::new(Hello))
    }

    /// Links `id` to `make`.
    pub fn link(self, id: &str, make: Make) -> Self {
        self.link_as(id, id, make)
    }

    /// Links `id` to `make`, which registers as `registers` (a lying plugin when they differ).
    pub fn link_as(mut self, id: &str, registers: &str, make: Make) -> Self {
        self.plugins.insert(id.into(), (registers.into(), make));
        self
    }

    /// A reload of `id` swaps in `make`'s plugin.
    pub fn reloading(mut self, id: &str, make: Make) -> Self {
        self.reloads.insert(id.into(), make);
        self
    }

    /// `id` hands over `make`'s in-process importers on every load and reload.
    pub fn importing(mut self, id: &str, make: MakeImporters) -> Self {
        self.importing.insert(id.into(), make);
        self
    }

    /// `id`'s in-process importers, fresh.
    fn importers(&self, id: &str) -> Vec<Arc<dyn concordia_assets::Importer>> {
        self.importing
            .get(id)
            .map(|make| make())
            .unwrap_or_default()
    }

    /// How often `id` was loaded (or tried).
    pub fn attempts(&self, id: &str) -> usize {
        self.attempts.lock().unwrap().get(id).copied().unwrap_or(0)
    }
}

/// `make`'s plugin registered as `id`.
fn registrar(id: &str, make: Make) -> Result<Registrar, ApiError> {
    let id = concordia_evolve_api::PluginId::new(id).unwrap();
    Registrar::load(id, make().as_ref())
        .map_err(|e| ApiError::new(ApiErrorKind::ScriptFailed, e.to_string()))
}

struct Linked {
    desc: PluginDesc,
    registrar: Arc<Registrar>,
    importers: Vec<Arc<dyn concordia_assets::Importer>>,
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
        *self
            .attempts
            .lock()
            .unwrap()
            .entry(plugin.id.to_string())
            .or_default() += 1;
        let (registers, make) = self.plugins.get(plugin.id.as_str()).ok_or_else(|| {
            ApiError::new(
                ApiErrorKind::ScriptFailed,
                format!("{} is not linked", plugin.id),
            )
        })?;
        let registrar = registrar(registers, *make)?;
        let desc = registrar.desc().clone();
        let fresh = desc
            .module
            .components
            .iter()
            .all(|c| registry.get_by_name(&c.name).is_none());
        if fresh {
            concordia_script::register_module(registry, &desc.module)
                .map_err(|e| ApiError::new(ApiErrorKind::ScriptFailed, e.to_string()))?;
        }
        Ok(Box::new(Linked {
            desc,
            registrar: Arc::new(registrar),
            importers: self.importers(plugin.id.as_str()),
        }))
    }

    fn reload(
        &self,
        loaded: &mut dyn LoadedPlugin,
        plugin: &PluginSpec<'_>,
        _: ReloadCtx<'_>,
    ) -> Result<(), ApiError> {
        let Some(make) = self.reloads.get(plugin.id.as_str()) else {
            return Ok(());
        };
        let registrar = registrar(plugin.id.as_str(), *make)?;
        let linked = loaded
            .as_any_mut()
            .downcast_mut::<Linked>()
            .expect("a linked plugin");
        linked.desc = registrar.desc().clone();
        linked.registrar = Arc::new(registrar);
        linked.importers = self.importers(plugin.id.as_str());
        Ok(())
    }
}

impl LoadedPlugin for Linked {
    fn desc(&self) -> &PluginDesc {
        &self.desc
    }

    fn importers(&self) -> &[Arc<dyn concordia_assets::Importer>] {
        &self.importers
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
        let any = !self.desc.importers.is_empty() || !self.desc.gen_providers.is_empty();
        any.then(|| Arc::new(HelloCalls) as Arc<dyn PluginCalls>)
    }
}

/// `hello.text` imports a `.greet` file as its upper-cased text (a prefab's text as a prefab);
/// `hello.words` writes `words` greetings chosen by the seed.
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
        if bytes.starts_with(b"// Concordia prefab") {
            return Ok(ImportedAsset {
                artifacts: vec![ImportedArtifact {
                    path: String::new(),
                    kind: "prefab".into(),
                    bytes: bytes.to_vec(),
                }],
                notes: Vec::new(),
            });
        }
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

    fn generate(
        &self,
        provider: &str,
        request: &Value,
        seed: u64,
    ) -> Result<GeneratedFile, PluginError> {
        assert_eq!(provider, super::PROVIDER);
        let words = request["words"]
            .as_u64()
            .ok_or_else(|| PluginError::InvalidParams("words must be a number".into()))?;
        let pick = ["hello", "hi", "hey"];
        let bytes = (0..words)
            .map(|i| pick[((seed + i) % 3) as usize])
            .collect::<Vec<_>>()
            .join(" ")
            .into_bytes();
        Ok(GeneratedFile {
            bytes,
            info: json!({"words": words}),
        })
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

/// An importer for `.stubx` files that is never called.
pub struct StubImporter;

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
