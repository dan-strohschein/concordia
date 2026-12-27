//! The module's state: its backends and the loaded modules.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use std::collections::BTreeMap;
use std::path::Path;

use concordia_graph_script::{GraphBackend, GraphModule, Mode};
use concordia_reflect::TypeRegistry;
use concordia_script::{ModuleSource, ScriptBackend, ScriptHost, ScriptModule, TestBackend};
use concordia_script_native::{NativeBackend, check_module_source};
use concordia_script_wasm::WasmBackend;

use crate::config::{ScriptEntry, ScriptKind, ScriptsConfig};
use crate::fingerprint::native_fingerprint;
use crate::packaged::PackagedScripts;

/// Where a loaded module comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Source {
    /// A file on disk.
    File(ScriptEntry),
    /// A module linked into the engine, by name.
    Linked(String),
}

impl Source {
    /// The backend's name, for reports.
    pub(crate) fn backend(&self) -> &'static str {
        match self {
            Self::File(entry) => match entry.kind {
                ScriptKind::Wasm => "wasm",
                ScriptKind::Native => "native",
                ScriptKind::Graph => "graph",
            },
            Self::Linked(_) => "linked",
        }
    }

    /// Where it comes from: the file, or the linked module's name.
    pub(crate) fn label(&self) -> String {
        match self {
            Self::File(entry) => entry.file().display().to_string(),
            Self::Linked(name) => name.clone(),
        }
    }
}

/// One loaded module.
pub(crate) struct Loaded {
    pub(crate) source: Source,
    pub(crate) host: ScriptHost,
    /// BLAKE3 of the loaded build (the file, or a linked module's description), as hex.
    pub(crate) hash: String,
}

/// A module build loaded from its source, with its content hash.
pub(crate) struct Build {
    pub(crate) module: Arc<dyn ScriptModule>,
    pub(crate) hash: String,
    /// The same module, for a graph (so `graph.trace` can reach it).
    pub(crate) graph: Option<Arc<GraphModule>>,
}

/// Backends and loaded modules.
pub(crate) struct Scripts {
    pub(crate) config: ScriptsConfig,
    pub(crate) linked: TestBackend,
    pub(crate) native: NativeBackend,
    wasm: Option<WasmBackend>,
    graph: Option<GraphBackend>,
    /// Loaded graph modules by name (for traces).
    pub(crate) graphs: BTreeMap<String, Arc<GraphModule>>,
    pub(crate) linked_names: Vec<String>,
    /// A packaged game's module code, used instead of the configured files.
    pub(crate) packaged: Option<PackagedScripts>,
    pub(crate) loaded: Vec<Loaded>,
    /// Sources that failed to load, with why (reported by `script.reload`).
    pub(crate) failed: Vec<(Source, String)>,
    /// The Build & Reload in progress, if any (one at a time; ADR-0384).
    pub(crate) build: Option<crate::build::RunningBuild>,
    /// The last reload each changed graph document caused, by path: (reloaded, why not).
    pub(crate) document_reloads: BTreeMap<String, (bool, Option<String>)>,
}

/// Shared access to [`Scripts`] (the module, its play setup and its methods).
#[derive(Clone)]
pub(crate) struct Handle(Arc<Mutex<Scripts>>);

impl Handle {
    pub(crate) fn new(config: ScriptsConfig, linked: TestBackend) -> Self {
        let native = NativeBackend::new(config.copies.clone());
        Self(Arc::new(Mutex::new(Scripts {
            config,
            linked,
            native,
            wasm: None,
            graph: None,
            graphs: BTreeMap::new(),
            linked_names: Vec::new(),
            packaged: None,
            loaded: Vec::new(),
            failed: Vec::new(),
            build: None,
            document_reloads: BTreeMap::new(),
        })))
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Scripts> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The engine-lifetime state the module registers, so its methods can find it.
pub(crate) struct ScriptsState(pub(crate) Handle);

impl Scripts {
    /// Loads the current build of `source` from disk (checking a native module's source
    /// first; compiling a graph against `registry`) or from the linked modules, and hashes it.
    pub(crate) fn load(
        &mut self,
        source: &Source,
        registry: &TypeRegistry,
    ) -> Result<Build, String> {
        match source {
            Source::Linked(name) => {
                let module = self
                    .linked
                    .load(&ModuleSource::Linked(name.clone()))
                    .map_err(|e| e.to_string())?;
                let desc = module.describe().map_err(|e| format!("describe: {e}"))?;
                let json = serde_json::to_vec(&desc).map_err(|e| e.to_string())?;
                Ok(Build {
                    module,
                    hash: blake3::hash(&json).to_hex().to_string(),
                    graph: None,
                })
            }
            Source::File(entry) if self.packaged.is_some() && entry.kind != ScriptKind::Graph => {
                self.load_packaged(entry)
            }
            Source::File(entry) => {
                let file = entry.file();
                let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
                let hash = blake3::hash(&bytes).to_hex().to_string();
                if entry.kind == ScriptKind::Graph {
                    let text =
                        String::from_utf8(bytes).map_err(|e| format!("{}: {e}", file.display()))?;
                    let name = graph_module_name(&file);
                    let graph = self
                        .graph()?
                        .load_graph(&name, &text, registry)
                        .map_err(|e| format!("{}: {e}", file.display()))?;
                    let module: Arc<dyn ScriptModule> = graph.clone();
                    return Ok(Build {
                        module,
                        hash,
                        graph: Some(graph),
                    });
                }
                let module = self.load_file(entry)?;
                let hash = match entry.kind {
                    // A native library's bytes differ between builds of one source (ADR-0072).
                    ScriptKind::Native => {
                        let desc = module.describe().map_err(|e| format!("describe: {e}"))?;
                        let json = serde_json::to_vec(&desc).map_err(|e| e.to_string())?;
                        native_fingerprint(&json, entry.source.as_deref())?
                    }
                    _ => hash,
                };
                Ok(Build {
                    module,
                    hash,
                    graph: None,
                })
            }
        }
    }

    /// The package's build of `entry`, with the fingerprint the project's own engine gives it.
    fn load_packaged(&mut self, entry: &ScriptEntry) -> Result<Build, String> {
        let path = crate::build::module_name(entry, &self.config.root);
        let packaged = self.packaged.clone().unwrap_or_default();
        let (module, hash) = match entry.kind {
            ScriptKind::Native => packaged.native(&path)?,
            _ => {
                let wasm = packaged.wasm(&path)?;
                let module: Arc<dyn ScriptModule> = self
                    .wasm()?
                    .load_precompiled(wasm)
                    .map_err(|e| format!("{path}: {e}"))?;
                (module, wasm.wasm_hash().to_owned())
            }
        };
        Ok(Build {
            module,
            hash,
            graph: None,
        })
    }

    fn load_file(&mut self, entry: &ScriptEntry) -> Result<Arc<dyn ScriptModule>, String> {
        let file = entry.file();
        let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
        match entry.kind {
            ScriptKind::Wasm => self
                .wasm()?
                .load(&ModuleSource::File(file.clone()))
                .map_err(|e| fail(&e)),
            ScriptKind::Graph => Err(fail(&"graphs load through Scripts::load")),
            ScriptKind::Native => {
                if let Some(source) = &entry.source {
                    check_module_source(source).map_err(|e| fail(&e))?;
                }
                self.native
                    .load(&ModuleSource::File(file.clone()))
                    .map_err(|e| fail(&e))
            }
        }
    }

    /// The graph backend, created on first use.
    fn graph(&mut self) -> Result<&GraphBackend, String> {
        if self.graph.is_none() {
            let mode = Mode::Wasm(self.config.wasm_config());
            self.graph = Some(GraphBackend::new(mode).map_err(|e| e.to_string())?);
        }
        self.graph
            .as_ref()
            .ok_or_else(|| "no graph backend".to_owned())
    }

    /// The WASM backend, created on first use.
    fn wasm(&mut self) -> Result<&WasmBackend, String> {
        if self.wasm.is_none() {
            let mut backend =
                WasmBackend::new(self.config.wasm_config()).map_err(|e| e.to_string())?;
            if let Some(dir) = &self.config.cache {
                backend = backend.with_cache(concordia_core::ddc::Ddc::new(dir.clone()));
            }
            self.wasm = Some(backend);
        }
        self.wasm
            .as_ref()
            .ok_or_else(|| "no WASM backend".to_owned())
    }

    /// Every configured source: script files in order, linked modules, then graphs (which may
    /// use the others' types).
    pub(crate) fn sources(&self) -> Vec<Source> {
        let files = |graphs: bool| {
            self.config
                .modules
                .iter()
                .filter(move |m| (m.kind == ScriptKind::Graph) == graphs)
                .cloned()
                .map(Source::File)
        };
        let linked = self.linked_names.iter().cloned().map(Source::Linked);
        files(false).chain(linked).chain(files(true)).collect()
    }
}

/// A graph module's name: its file's, without `.graph.ron` (`graphs/enemy.graph.ron` → `enemy`).
pub(crate) fn graph_module_name(file: &Path) -> String {
    let name = file
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    name.trim_end_matches(".graph.ron").to_owned()
}

impl Scripts {
    /// Keeps a successfully loaded build's graph module, under its module name.
    pub(crate) fn adopt(&mut self, name: String, graph: Option<Arc<GraphModule>>) {
        if let Some(graph) = graph {
            self.graphs.insert(name, graph);
        }
    }
}
