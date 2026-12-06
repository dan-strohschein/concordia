//! A plugin's importers and gen providers in the engine (M6 6.5b): forwarding `Importer`s in the
//! asset database and `ContentProvider`s in `gen`'s registry, added on load and removed on unload.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use concordia_api::{ApiError, ApiErrorKind, Engine};
use concordia_assets::{
    AssetDb, AssetError, AssetKind, Artifact, ImportInput, ImportOutput, Importer,
};
use concordia_evolve_api::{GenDesc, ImportedAsset, ImporterDesc, PluginDesc, PluginError};
use concordia_gen::{ContentProvider, GenContext, GenError, GenKind, Generated, ProviderRegistry};
use semver::Version;
use serde_json::{Value, json};

use super::host::PluginCalls;

/// Registers `desc`'s importers and gen providers, forwarding to `calls`; a project without the
/// assets or gen module skips that extension point.
pub(crate) fn add(
    engine: &mut Engine,
    desc: &PluginDesc,
    version: &Version,
    calls: &Arc<dyn PluginCalls>,
) -> Result<(), ApiError> {
    let providers = desc
        .gen_providers
        .iter()
        .map(|g| PluginProvider::new(desc, g, version, calls))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(db) = engine.state_mut::<AssetDb>() {
        for importer in &desc.importers {
            db.register(Arc::new(PluginImporter::new(desc, importer, version, calls)));
        }
    }
    if let Some(registry) = engine.state_mut::<ProviderRegistry>() {
        *registry = providers
            .into_iter()
            .fold(registry.clone(), |r, p| r.with(Arc::new(p)));
    }
    Ok(())
}

/// Removes what [`add`] registered for `desc`.
pub(crate) fn remove(engine: &mut Engine, desc: &PluginDesc) {
    if let Some(db) = engine.state_mut::<AssetDb>() {
        for importer in &desc.importers {
            db.unregister(&importer_name(desc, importer));
        }
    }
    if let Some(registry) = engine.state_mut::<ProviderRegistry>() {
        *registry = desc
            .gen_providers
            .iter()
            .fold(registry.clone(), |r, g| r.without(&g.id));
    }
}

/// The asset database name of a plugin importer: `<plugin-id>/<importer>`.
pub(crate) fn importer_name(desc: &PluginDesc, importer: &ImporterDesc) -> String {
    format!("{}/{}", desc.id, importer.name)
}

/// A version that moves with the plugin's version and the item's own (so an update re-imports
/// or regenerates).
fn version_of(plugin: &Version, item: u32) -> u32 {
    let hash = blake3::hash(format!("{plugin}#{item}").as_bytes());
    let bytes = hash.as_bytes();
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// `text` with a `'static` lifetime, leaked once per distinct value (importer names and
/// extensions are few, and the `Importer` trait asks for `'static`).
fn intern(text: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut names = NAMES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    names
        .entry(text.to_owned())
        .or_insert_with(|| Box::leak(text.to_owned().into_boxed_str()))
}

/// `list` as a `'static` slice, leaked once per distinct list.
fn intern_list(list: &[String]) -> &'static [&'static str] {
    static LISTS: OnceLock<Mutex<HashMap<Vec<String>, &'static [&'static str]>>> = OnceLock::new();
    let mut lists = LISTS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    lists.entry(list.to_vec()).or_insert_with(|| {
        let items: Vec<&'static str> = list.iter().map(|s| intern(s)).collect();
        Box::leak(items.into_boxed_slice())
    })
}

/// An importer that forwards to a plugin's `import_asset`.
struct PluginImporter {
    name: &'static str,
    importer: String,
    version: u32,
    extensions: &'static [&'static str],
    calls: Arc<dyn PluginCalls>,
}

impl PluginImporter {
    fn new(
        desc: &PluginDesc,
        importer: &ImporterDesc,
        version: &Version,
        calls: &Arc<dyn PluginCalls>,
    ) -> Self {
        Self {
            name: intern(&importer_name(desc, importer)),
            importer: importer.name.clone(),
            version: version_of(version, importer.version),
            extensions: intern_list(&importer.extensions),
            calls: Arc::clone(calls),
        }
    }
}

impl Importer for PluginImporter {
    fn name(&self) -> &'static str {
        self.name
    }

    fn version(&self) -> u32 {
        self.version
    }

    fn extensions(&self) -> &'static [&'static str] {
        self.extensions
    }

    fn default_settings(&self) -> Value {
        json!({})
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let path = input.path.to_string_lossy().replace('\\', "/");
        let failed = |reason: String| AssetError::Import {
            path: PathBuf::from(&path),
            reason,
        };
        let imported = self
            .calls
            .import_asset(&self.importer, &path, input.bytes, input.settings)
            .map_err(|e| failed(e.to_string()))?;
        output(imported).map_err(failed)
    }
}

/// A plugin's import result as the asset database's.
fn output(imported: ImportedAsset) -> Result<ImportOutput, String> {
    let mut artifacts = std::collections::BTreeMap::new();
    for artifact in imported.artifacts {
        let kind: AssetKind = serde_json::from_value(Value::String(artifact.kind.clone()))
            .map_err(|_| format!("artifact {:?} has unknown kind {:?}", artifact.path, artifact.kind))?;
        let bytes = artifact.bytes;
        if artifacts.insert(artifact.path.clone(), Artifact { kind, bytes }).is_some() {
            return Err(format!("artifact {:?} is returned twice", artifact.path));
        }
    }
    Ok(ImportOutput {
        artifacts,
        notes: imported.notes,
        ..ImportOutput::default()
    })
}

/// A gen provider that forwards to a plugin's `generate`.
struct PluginProvider {
    desc: GenDesc,
    kind: GenKind,
    version: u32,
    calls: Arc<dyn PluginCalls>,
}

impl PluginProvider {
    fn new(
        plugin: &PluginDesc,
        desc: &GenDesc,
        version: &Version,
        calls: &Arc<dyn PluginCalls>,
    ) -> Result<Self, ApiError> {
        let kind = serde_json::from_value(Value::String(desc.kind.clone())).map_err(|_| {
            ApiError::new(
                ApiErrorKind::ScriptFailed,
                format!(
                    "plugin {}: gen provider {} has unknown kind {:?}",
                    plugin.id, desc.id, desc.kind
                ),
            )
        })?;
        Ok(Self {
            desc: desc.clone(),
            kind,
            version: version_of(version, 0),
            calls: Arc::clone(calls),
        })
    }
}

impl ContentProvider for PluginProvider {
    fn id(&self) -> &str {
        &self.desc.id
    }

    fn kind(&self) -> GenKind {
        self.kind
    }

    fn version(&self) -> u32 {
        self.version
    }

    fn extensions(&self) -> Vec<&str> {
        self.desc.extensions.iter().map(String::as_str).collect()
    }

    fn request_schema(&self) -> Value {
        self.desc.request_schema.clone()
    }

    fn procedural(&self) -> bool {
        self.desc.procedural
    }

    fn generate(
        &self,
        request: &Value,
        seed: u64,
        _ctx: &GenContext<'_>,
    ) -> Result<Generated, GenError> {
        let bytes = self
            .calls
            .generate(&self.desc.id, request, seed)
            .map_err(|e| gen_error(&e))?;
        Ok(Generated {
            bytes,
            info: json!({}),
            settings: None,
            inputs: Vec::new(),
        })
    }
}

/// A plugin's generate error as `gen`'s: bad params name the request.
fn gen_error(error: &PluginError) -> GenError {
    match error {
        PluginError::InvalidParams(reason) => GenError::invalid("request", reason.clone()),
        other => GenError::Output(other.to_string()),
    }
}
