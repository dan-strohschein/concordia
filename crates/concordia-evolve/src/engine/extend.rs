//! A plugin's importers and gen providers in the engine (M6 6.5b): forwarding `Importer`s in the
//! asset database and `ContentProvider`s in `gen`'s registry, added on load and removed on unload.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use concordia_api::{ApiError, ApiErrorKind, Engine};
use concordia_assets::{
    Artifact, AssetDb, AssetError, AssetKind, ImportInput, ImportOutput, Importer,
};
use concordia_evolve_api::{
    GenDesc, ImportedAsset, ImporterDesc, PluginDesc, PluginError, PluginId,
};
use concordia_gen_api::{
    ContentProvider, GenContext, GenError, GenKind, Generated, ProviderRegistry,
};
use semver::Version;
use serde_json::{Value, json};

use super::host::{LoadedPlugin, PluginCalls};

/// Who serves each gen provider id and importer extension among the loaded plugins; anything
/// registered that no plugin serves is the engine's.
#[derive(Debug, Default)]
pub(crate) struct Owners {
    providers: BTreeMap<String, Owner>,
    extensions: BTreeMap<String, Owner>,
}

/// A plugin serving a provider id or an extension, and whether it forwards it (WASM, process).
#[derive(Debug, Clone)]
struct Owner {
    plugin: PluginId,
    forwarded: bool,
}

impl Owners {
    /// Records what `plugin` serves: its forwarded providers and importers, then its in-process ones.
    pub(crate) fn add(&mut self, plugin: &dyn LoadedPlugin, in_process: &InProcess) {
        let id = &plugin.desc().id;
        let owner = |forwarded| Owner {
            plugin: id.clone(),
            forwarded,
        };
        if plugin.extensions().is_some() {
            for g in &plugin.desc().gen_providers {
                self.providers.insert(g.id.clone(), owner(true));
            }
            for ext in plugin.desc().importers.iter().flat_map(|i| &i.extensions) {
                self.extensions.insert(ext.clone(), owner(true));
            }
        }
        for p in &in_process.providers {
            self.providers.insert(p.id().to_owned(), owner(false));
        }
        for ext in in_process.importers.iter().flat_map(|i| i.extensions()) {
            self.extensions.insert((*ext).to_owned(), owner(false));
        }
    }

    /// Who serves provider `id`: a plugin, else the engine.
    fn provider(&self, id: &str) -> String {
        name(self.providers.get(id))
    }

    /// Who imports extension `ext`: a plugin, else the engine.
    fn extension(&self, ext: &str) -> String {
        name(self.extensions.get(ext))
    }
}

/// `plugin <id>`, or `the engine` for no plugin.
fn name(owner: Option<&Owner>) -> String {
    owner.map_or_else(
        || "the engine".to_owned(),
        |o| format!("plugin {}", o.plugin),
    )
}

/// Refuses `plugin` when it would take over a gen provider id or importer extension someone
/// else serves (D5's rule for methods): a forwarded (WASM or process) one may take over nothing,
/// and an in-process one (6.7a's first-party plugins replace built-ins) nothing a forwarded
/// plugin serves. Checked before anything of it is registered.
pub(crate) fn check_clashes(
    engine: &Engine,
    plugin: &dyn LoadedPlugin,
    owners: &Owners,
) -> Result<(), ApiError> {
    let id = &plugin.desc().id;
    if plugin.extensions().is_some() {
        check_forwarded(engine, plugin.desc(), owners)?;
    }
    let forwarded = |owner: Option<&Owner>| owner.is_some_and(|o| o.forwarded);
    for p in plugin.providers() {
        if forwarded(owners.providers.get(p.id())) {
            return Err(clash(
                &format!("gen provider {}", p.id()),
                &owners.provider(p.id()),
                id,
            ));
        }
    }
    for ext in plugin.importers().iter().flat_map(|i| i.extensions()) {
        if forwarded(owners.extensions.get(*ext)) {
            return Err(clash(
                &format!("importer extension .{ext}"),
                &owners.extension(ext),
                id,
            ));
        }
    }
    Ok(())
}

/// [`check_clashes`] for `desc`'s forwarded providers and importers, against everything
/// registered.
fn check_forwarded(engine: &Engine, desc: &PluginDesc, owners: &Owners) -> Result<(), ApiError> {
    if let Some(registry) = engine.state::<ProviderRegistry>() {
        for g in &desc.gen_providers {
            if registry.get(&g.id).is_some() {
                let what = format!("gen provider {}", g.id);
                return Err(clash(&what, &owners.provider(&g.id), &desc.id));
            }
        }
    }
    if let Some(db) = engine.state::<AssetDb>() {
        for importer in &desc.importers {
            for ext in &importer.extensions {
                if db
                    .importers()
                    .iter()
                    .any(|i| i.extensions().contains(&ext.as_str()))
                {
                    let what = format!("importer extension .{ext}");
                    return Err(clash(&what, &owners.extension(ext), &desc.id));
                }
            }
        }
    }
    Ok(())
}

/// `what` is served by both `held` and plugin `plugin` (NotPermitted, naming both owners).
fn clash(what: &str, held: &str, plugin: &PluginId) -> ApiError {
    ApiError::new(
        ApiErrorKind::NotPermitted,
        format!("{what} is provided by both {held} and plugin {plugin}; nothing of plugin {plugin} was enabled"),
    )
    .suggest([format!(
        "give it an id or extension of its own in plugin {plugin}"
    )])
}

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
            db.register(Arc::new(PluginImporter::new(
                desc, importer, version, calls,
            )));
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

/// What a plugin registered as it is (a linked plugin's in-process importers and gen providers,
/// 6.7a), and the providers those shadowed, so its removal can restore them.
#[derive(Default)]
pub(crate) struct InProcess {
    importers: Vec<Arc<dyn Importer>>,
    providers: Vec<Arc<dyn ContentProvider>>,
    shadowed: Vec<Arc<dyn ContentProvider>>,
}

impl InProcess {
    /// Takes over what `removed` shadowed in place of `removed`'s own providers, so removing this
    /// plugin later never restores a provider whose plugin is gone.
    pub(crate) fn inherit(&mut self, removed: &InProcess) {
        let gone =
            |p: &Arc<dyn ContentProvider>| removed.providers.iter().any(|r| Arc::ptr_eq(r, p));
        if !self.shadowed.iter().any(gone) {
            return;
        }
        self.shadowed.retain(|p| !gone(p));
        for old in &removed.shadowed {
            if !self.shadowed.iter().any(|p| Arc::ptr_eq(p, old)) {
                self.shadowed.push(Arc::clone(old));
            }
        }
    }
}

/// Registers `importers` ahead of the built-in ones (which they shadow for shared extensions)
/// and `providers` in place of any with their ids.
pub(crate) fn add_in_process(
    engine: &mut Engine,
    importers: &[Arc<dyn Importer>],
    providers: &[Arc<dyn ContentProvider>],
) -> InProcess {
    if let Some(db) = engine.state_mut::<AssetDb>() {
        for importer in importers {
            db.register(Arc::clone(importer));
        }
    }
    let mut shadowed = Vec::new();
    if let Some(registry) = engine.state_mut::<ProviderRegistry>() {
        shadowed.extend(
            providers
                .iter()
                .filter_map(|p| registry.get(p.id()).cloned())
                .filter(|old| !providers.iter().any(|p| Arc::ptr_eq(p, old))),
        );
        *registry = providers
            .iter()
            .fold(registry.clone(), |r, p| r.with(Arc::clone(p)));
    }
    InProcess {
        importers: importers.to_vec(),
        providers: providers.to_vec(),
        shadowed,
    }
}

/// Removes what [`add_in_process`] registered, by instance, and restores a shadowed provider
/// whose id nothing else serves now.
pub(crate) fn remove_in_process(engine: &mut Engine, added: InProcess) {
    if let Some(db) = engine.state_mut::<AssetDb>() {
        for importer in &added.importers {
            db.unregister_instance(importer);
        }
    }
    if let Some(registry) = engine.state_mut::<ProviderRegistry>() {
        let without = added
            .providers
            .iter()
            .fold(registry.clone(), |r, p| r.without_instance(p));
        *registry = added.shadowed.into_iter().fold(without, |r, old| {
            if r.get(old.id()).is_some() {
                r
            } else {
                r.with(old)
            }
        });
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

/// A gen provider's version: the one it declares, else its plugin's semver major, so a rebuild
/// of the same declared version keeps `inputs_hash` (and `gen.restore`) stable.
fn provider_version(desc: &GenDesc, plugin: &Version) -> u32 {
    desc.version
        .unwrap_or_else(|| u32::try_from(plugin.major).unwrap_or(u32::MAX))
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
    /// The plugin sees the path, so its output may depend on it.
    fn keys_on_identity(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        self.name
    }

    fn version(&self) -> u32 {
        self.version
    }
    fn output_types(&self) -> Vec<&'static concordia_reflect::TypeInfo> {
        vec![]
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
        let kind = asset_kind(&artifact.kind).ok_or_else(|| {
            format!(
                "artifact {:?} has unknown kind {:?} (e.g. \"texture\", \"mesh\", \"anim_graph\")",
                artifact.path, artifact.kind
            )
        })?;
        let bytes = artifact.bytes;
        if artifacts
            .insert(artifact.path.clone(), Artifact { kind, bytes })
            .is_some()
        {
            return Err(format!("artifact {:?} is returned twice", artifact.path));
        }
    }
    Ok(ImportOutput {
        artifacts,
        notes: imported.notes,
        ..ImportOutput::default()
    })
}

/// The asset kind a plugin names in snake case (`texture`, `anim_graph`).
fn asset_kind(name: &str) -> Option<AssetKind> {
    let valid = name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        && name.split('_').all(|word| !word.is_empty());
    let pascal: String = name
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect();
    valid
        .then(|| serde_json::from_value(Value::String(pascal)).ok())
        .flatten()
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
            version: provider_version(desc, version),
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
        let file = self
            .calls
            .generate(&self.desc.id, request, seed)
            .map_err(|e| gen_error(&e))?;
        Ok(Generated {
            bytes: file.bytes,
            info: file.info,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_kinds_are_named_in_snake_case() {
        assert_eq!(asset_kind("texture"), Some(AssetKind::Texture));
        assert_eq!(asset_kind("anim_graph"), Some(AssetKind::AnimGraph));
        assert_eq!(asset_kind("vfx_effect"), Some(AssetKind::VfxEffect));
        for bad in ["Texture", "", "_", "texture_", "nope", "anim-graph"] {
            assert_eq!(asset_kind(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn provider_versions_are_declared_or_the_plugin_major() {
        let mut desc = GenDesc {
            id: "acme.x.noise".into(),
            kind: "texture".into(),
            extensions: vec!["png".into()],
            request_schema: json!({}),
            procedural: true,
            version: Some(7),
        };
        let v = |text: &str| Version::parse(text).unwrap();
        assert_eq!(provider_version(&desc, &v("2.3.4")), 7);
        desc.version = None;
        assert_eq!(provider_version(&desc, &v("2.3.4")), 2);
        assert_eq!(
            provider_version(&desc, &v("2.9.0")),
            2,
            "minor builds keep it"
        );
        assert_eq!(provider_version(&desc, &v("4294967296.0.0")), u32::MAX);
    }

    #[test]
    fn versions_move_with_the_plugin_and_the_item() {
        let v1 = Version::new(1, 0, 0);
        let v2 = Version::new(1, 0, 1);
        assert_eq!(version_of(&v1, 1), version_of(&v1, 1));
        assert_ne!(version_of(&v1, 1), version_of(&v2, 1));
        assert_ne!(version_of(&v1, 1), version_of(&v1, 2));
    }
}
