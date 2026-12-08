//! A project with one plugin (`acme.hello`) and an engine with the plugins module, for the
//! engine-integration tests (M6 6.5b).
#![allow(dead_code, missing_docs)]

pub mod host;

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::{Arc, Mutex};

use concordia_api::{ApiError, Engine, EngineConfig};
use concordia_core::id::SessionId;
use concordia_evolve::{PluginId, PluginsModule};
use serde_json::{Value, json};

pub const ID: &str = "acme.hello";
pub const COMPONENT: &str = "acme.hello.Greeter";
/// The test plugin's importer (for `.greet` files).
pub const IMPORTER: &str = "hello.text";
/// Its gen provider (writes `.greet` files).
pub const PROVIDER: &str = "hello.words";
/// The output version `acme.hello` declares for its gen provider.
pub const PROVIDER_VERSION: u32 = 7;

/// The example native plugin (`examples/plugins/hello-native`), linked by the native tests.
pub const NATIVE_ID: &str = "concordia.hello-native";

pub const TOML: &str = "[project]\nname = \"p\"\n\n# Plugins this project may load.\n[plugins]\n\"acme.hello\" = { path = \"plugins/hello\", enabled = false }\n";

const MANIFEST: &str = r#"[plugin]
id = "acme.hello"
version = "1.0.0"
concordia = "*"
evolve_api = "^0.1"
license = "MIT"
description = "Greets."

[[module]]
kind = "native"
path = "build/hello"
targets = ["runtime", "editor"]
"#;

pub fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A project listing `acme.hello` (disabled) in `[plugins]`.
pub fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "concordia.toml", TOML);
    write(dir.path(), "plugins/hello/evolve.toml", MANIFEST);
    dir
}

pub struct Rig {
    pub dir: tempfile::TempDir,
    pub engine: Engine,
    pub session: SessionId,
    pub events: Arc<Mutex<Vec<Value>>>,
    pub host: Arc<host::LinkedHost>,
}

/// How a test engine is built.
pub struct Setup {
    pub threads: usize,
    pub host: Arc<host::LinkedHost>,
    /// Loads native plugins with 6.3's host instead of the fake `host`.
    pub native: Option<Arc<concordia_evolve::NativeHost>>,
    /// Adds the Studio module on `studio/` (after `concordia_studio::init`).
    pub studio: bool,
    /// The first-party plugins whose engine approvals count (6.7a).
    pub first_party: concordia_evolve::FirstParty,
    /// The engine's own importers (built in, not a plugin's).
    pub importers: Vec<Arc<dyn concordia_assets::Importer>>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            threads: 1,
            host: Arc::new(host::LinkedHost::hello()),
            native: None,
            studio: false,
            first_party: concordia_evolve::FirstParty::default(),
            importers: Vec::new(),
        }
    }
}

pub fn config(root: &Path, setup: &Setup) -> EngineConfig {
    let mut config = EngineConfig::new(root);
    config.deterministic_ids = Some(7);
    config.threads = NonZeroUsize::new(setup.threads).unwrap();
    config.journal.sync = false;
    config.known_plugins = [ID, NATIVE_ID]
        .into_iter()
        .map(|id| PluginId::new(id).unwrap())
        .collect();
    let mut modules: Vec<Arc<dyn concordia_api::EngineModule>> = vec![
        Arc::new(
            setup
                .importers
                .iter()
                .cloned()
                .fold(concordia_assets::AssetsModule::new(root), |m, i| {
                    m.with_importer(i)
                }),
        ),
        Arc::new(concordia_gen::GenModule::new(
            &concordia_gen::GenConfig::default(),
        )),
    ];
    if setup.studio {
        modules.push(Arc::new(concordia_studio::StudioModule::new(
            root, "studio",
        )));
    }
    let host: Arc<dyn concordia_evolve::PluginHost> = match &setup.native {
        Some(native) => native.clone(),
        None => setup.host.clone(),
    };
    modules.push(Arc::new(
        PluginsModule::new(root)
            .with_host(host)
            .with_first_party(setup.first_party.clone()),
    ));
    config.modules = modules;
    config
}

/// Lists plugin `id` in `[plugins]` (with a manifest in `plugins/<id>`).
pub fn add_plugin(root: &Path, id: &str, enabled: bool) {
    let dir = format!("plugins/{id}");
    write(
        root,
        &format!("{dir}/evolve.toml"),
        &MANIFEST.replace(ID, id),
    );
    let entry = format!("\"{id}\" = {{ path = \"{dir}\", enabled = {enabled} }}\n");
    let toml = std::fs::read_to_string(root.join("concordia.toml")).unwrap() + &entry;
    write(root, "concordia.toml", &toml);
}

impl Rig {
    /// The engine on `dir`, a session as `agent:test` collecting pushed events, and a scene.
    pub fn new(dir: tempfile::TempDir) -> Self {
        Self::with_threads(dir, 1)
    }

    pub fn with_threads(dir: tempfile::TempDir, threads: usize) -> Self {
        let setup = Setup {
            threads,
            ..Setup::default()
        };
        Self::build(dir, setup)
    }

    /// The engine `setup` describes on `dir`.
    pub fn build(dir: tempfile::TempDir, setup: Setup) -> Self {
        let mut engine = Engine::new(config(dir.path(), &setup)).unwrap();
        let session = engine.open_session();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        engine.set_event_sink(session, Box::new(move |e| sink.lock().unwrap().push(e)));
        let mut rig = Self {
            dir,
            engine,
            session,
            events,
            host: setup.host,
        };
        rig.ok(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        rig
    }

    /// [`Rig::new`] with `scenes/test.scene.ron` created and open.
    pub fn ready(dir: tempfile::TempDir) -> Self {
        let mut rig = Self::new(dir);
        rig.ok(
            "scene.new",
            json!({"path": "scenes/test.scene.ron", "name": "Test"}),
        );
        rig
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    pub fn toml(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("concordia.toml")).unwrap()
    }

    pub fn has_method(&self, name: &str) -> bool {
        self.engine.methods().lookup(name).is_some()
    }
}
