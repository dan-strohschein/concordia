//! Project content for gameplay scripts (M21 21.34, 21.36): the play world's `DataService`.
//! Unreal's `UAssetManager` loading a data asset by its soft object path, `IAssetRegistry`
//! listing assets by path and class, and `FFileHelper::LoadFileToString` over project content.
//! A script names a document or text file by its project path, or by the path it was imported
//! from (Godot's `load("res://….tres")`): the first such lookup builds the registry from every
//! import's `asset-registry.ron` and every data document's `source`. Content is read once per
//! play session and kept; it is fixed during play, so replays read the same.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use concordia_core::id::AssetId;
use concordia_script_protocol::data::DataDoc;
use concordia_script_protocol::query::DataService;
use concordia_script_protocol::reference::AssetRef;
use concordia_script_protocol::registry::{AssetEntry, AssetQuery, TEXT_CLASS, source_key};

use crate::asset_registry::{REGISTRY_FILE, read_registry};
use crate::data_doc::read_data_doc;
use crate::pack_source::PackSource;

/// The data document file suffix.
const SUFFIX: &str = ".data.ron";

/// The largest text asset a script may read (16 MiB).
pub const MAX_TEXT_BYTES: u64 = 16 << 20;

/// Reads a project's data documents, registry and text assets for scripts.
#[derive(Debug)]
pub struct ScriptData {
    root: PathBuf,
    /// The package assets are read from; `None` reads the project's import sidecars.
    pack: Option<Arc<PackSource>>,
    state: Mutex<Loaded>,
}

/// What a session has read so far.
#[derive(Debug, Default)]
struct Loaded {
    /// Documents by project path.
    docs: BTreeMap<String, DataDoc>,
    /// Text assets by project path.
    texts: BTreeMap<String, String>,
    /// The registry; built on the first lookup by source or listing.
    registry: Option<Registry>,
    /// Asset ids by the project path of their source file (M21 21.39).
    ids: BTreeMap<String, AssetId>,
}

/// Every registered asset, sorted, and its indexes by source key.
#[derive(Debug, Default)]
struct Registry {
    entries: Vec<AssetEntry>,
    by_key: BTreeMap<String, Vec<usize>>,
}

impl Registry {
    /// The project's registry files' entries, plus each data document's own `source` (documents
    /// written by hand or before registries); unreadable files are left out.
    fn build(root: &Path, docs: &mut BTreeMap<String, DataDoc>) -> Self {
        let mut entries = Vec::new();
        for path in crate::files::project_paths(root) {
            if path == REGISTRY_FILE || path.ends_with(&format!("/{REGISTRY_FILE}")) {
                let read = std::fs::read_to_string(root.join(&path)).ok();
                if let Some(doc) = read.and_then(|t| read_registry(&t).ok()) {
                    entries.extend(doc.entries);
                }
            } else if path.ends_with(SUFFIX) {
                let Ok(doc) = read_doc(root, &path) else {
                    continue;
                };
                if let Some(source) = &doc.source {
                    entries.push(AssetEntry {
                        source: source.clone(),
                        path: path.clone(),
                        class: doc.r#type.clone(),
                    });
                }
                docs.insert(path, doc);
            }
        }
        entries.sort();
        entries.dedup();
        let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, e) in entries.iter().enumerate() {
            by_key.entry(e.key().to_owned()).or_default().push(i);
        }
        Self { entries, by_key }
    }

    /// The one entry with source `reference` that `pick` keeps; `what` names it in errors.
    fn find(
        &self,
        reference: &str,
        what: &str,
        pick: impl Fn(&AssetEntry) -> bool,
    ) -> Option<Result<String, String>> {
        let found: Vec<&str> = self
            .by_key
            .get(source_key(reference))?
            .iter()
            .map(|&i| &self.entries[i])
            .filter(|e| pick(e))
            .map(|e| e.path.as_str())
            .collect();
        match found.as_slice() {
            [] => None,
            [one] => Some(Ok((*one).to_owned())),
            many => Some(Err(format!(
                "{reference:?} names more than one {what} ({}); name one by its project path",
                many.join(", ")
            ))),
        }
    }
}

impl ScriptData {
    /// A service over the project at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            pack: None,
            state: Mutex::new(Loaded::default()),
        }
    }

    /// Finds imported assets in `pack`'s index (a packaged game ships no import sidecars).
    pub fn with_pack(mut self, pack: Arc<PackSource>) -> Self {
        self.pack = Some(pack);
        self
    }

    /// Whether the project file `path` was imported: the package has it, or it has a sidecar.
    fn is_imported(&self, path: &str) -> bool {
        match &self.pack {
            Some(pack) => pack.id_at(Path::new(path)).is_some(),
            None => self.sidecar(path).is_file(),
        }
    }

    /// Where the import sidecar of the project file `path` is.
    fn sidecar(&self, path: &str) -> PathBuf {
        self.root.join(format!("{path}{}", crate::Sidecar::SUFFIX))
    }

    /// The id the project file `path` was imported under.
    fn imported_id(&self, path: &str) -> Result<AssetId, String> {
        match &self.pack {
            Some(pack) => pack
                .id_at(Path::new(path))
                .ok_or_else(|| format!("{path} is not in the package")),
            None => crate::Sidecar::read(&self.sidecar(path))
                .map(|s| s.id)
                .map_err(|e| format!("{path} has no readable import sidecar: {e}")),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Loaded> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The registry, built on first use.
    fn registry<'l>(&self, loaded: &'l mut Loaded) -> &'l Registry {
        let Loaded { docs, registry, .. } = loaded;
        registry.get_or_insert_with(|| Registry::build(&self.root, docs))
    }

    /// The project path of the data document `reference` names.
    fn resolve_data(&self, loaded: &mut Loaded, reference: &str) -> Result<String, String> {
        if reference.ends_with(SUFFIX) {
            concordia_command::check_document_path(reference)?;
            return Ok(reference.to_owned());
        }
        self.registry(loaded)
            .find(reference, "data document", |e| e.path.ends_with(SUFFIX))
            .unwrap_or_else(|| {
                Err(format!(
                    "no data document was imported from {reference:?}; name a `.data.ron` path \
                     or import the resource"
                ))
            })
    }

    /// The project path of the text asset `reference` names: a registered source, else a
    /// project path.
    fn resolve_text(&self, loaded: &mut Loaded, reference: &str) -> Result<String, String> {
        let registered = self
            .registry(loaded)
            .find(reference, "text asset", |e| e.class == TEXT_CLASS);
        match registered {
            Some(found) => found,
            None if source_key(reference) != reference => Err(format!(
                "no text asset was imported from {reference:?}; import the file or name its \
                 project path"
            )),
            None => {
                check_content_path(&self.root, reference)?;
                Ok(reference.to_owned())
            }
        }
    }
}

impl ScriptData {
    /// The project path of the imported asset `reference` names: a registered source that was
    /// imported, else a project path.
    fn resolve_asset(&self, loaded: &mut Loaded, reference: &str) -> Result<String, String> {
        let registered = self
            .registry(loaded)
            .find(reference, "imported asset", |e| self.is_imported(&e.path));
        match registered {
            Some(found) => found,
            None if source_key(reference) != reference => Err(format!(
                "no asset was imported from {reference:?}; import the file or name its project \
                 path"
            )),
            None => {
                concordia_command::check_document_path(reference)?;
                Ok(reference.to_owned())
            }
        }
    }

    /// The asset registered under `reference` itself, `#` and all (M21 21.55: a material made
    /// from a script's shader-code constant, `res://<script>.gd#<NAME>`), if one is.
    fn registered_whole(&self, reference: &str) -> Result<Option<AssetId>, String> {
        let mut loaded = self.lock();
        let found = self
            .registry(&mut loaded)
            .find(reference, "imported asset", |e| self.is_imported(&e.path));
        match found {
            Some(file) => self.id_of(&mut loaded, &file?).map(Some),
            None => Ok(None),
        }
    }

    /// The id of the imported asset at project path `path`, read once per session.
    fn id_of(&self, loaded: &mut Loaded, path: &str) -> Result<AssetId, String> {
        if let Some(id) = loaded.ids.get(path) {
            return Ok(*id);
        }
        let id = self.imported_id(path)?;
        loaded.ids.insert(path.to_owned(), id);
        Ok(id)
    }
}

/// Registry classes a script can spawn, in the order a source's entries are preferred.
pub(crate) const SPAWNABLE: [&str; 3] = ["Prefab", "Scene", "Model"];

impl ScriptData {
    /// The registry entry of the prefab, scene or model a script spawns from `reference`, a path
    /// it was imported from (M21 21.41): a prefab first, then a scene, then a model.
    pub(crate) fn spawnable(&self, reference: &str) -> Result<AssetEntry, String> {
        let mut loaded = self.lock();
        let registry = self.registry(&mut loaded);
        for class in SPAWNABLE {
            if let Some(found) = registry.find(reference, class, |e| e.class == class) {
                let path = found?;
                return Ok(AssetEntry {
                    source: reference.to_owned(),
                    path,
                    class: class.to_owned(),
                });
            }
        }
        Err(format!(
            "nothing spawnable was imported from {reference:?} (a scene, prefab or model); name a \
             `.scene.ron` or `.prefab.ron` path or import the file"
        ))
    }
}

impl DataService for ScriptData {
    fn data(&self, reference: &str) -> Result<DataDoc, String> {
        let reference = non_empty(reference, "a data reference")?;
        let mut loaded = self.lock();
        let path = self.resolve_data(&mut loaded, reference)?;
        if let Some(doc) = loaded.docs.get(&path) {
            return Ok(doc.clone());
        }
        let doc = read_doc(&self.root, &path)?;
        loaded.docs.insert(path, doc.clone());
        Ok(doc)
    }

    fn assets(&self, query: &AssetQuery) -> Result<Vec<AssetEntry>, String> {
        query.validate()?;
        let mut loaded = self.lock();
        Ok(self
            .registry(&mut loaded)
            .entries
            .iter()
            .filter(|e| query.matches(e))
            .cloned()
            .collect())
    }

    fn asset_ref(&self, reference: &str) -> Result<AssetRef, String> {
        let reference = non_empty(reference, "an asset reference")?;
        if reference.starts_with("asset:") || reference.starts_with("builtin:") {
            return reference.parse().map_err(|e| format!("{e}"));
        }
        if reference.contains('#')
            && let Some(id) = self.registered_whole(reference)?
        {
            return Ok(AssetRef::Asset { id, sub: None });
        }
        let (path, sub) = match reference.split_once('#') {
            Some((path, sub)) if !sub.is_empty() => (path, Some(sub.to_owned())),
            Some(_) => return Err(format!("{reference:?} names an empty sub-asset")),
            None => (reference, None),
        };
        let mut loaded = self.lock();
        let file = self.resolve_asset(&mut loaded, path)?;
        let id = self.id_of(&mut loaded, &file)?;
        Ok(AssetRef::Asset { id, sub })
    }

    fn text(&self, reference: &str) -> Result<String, String> {
        let reference = non_empty(reference, "a text reference")?;
        let mut loaded = self.lock();
        let path = self.resolve_text(&mut loaded, reference)?;
        if let Some(text) = loaded.texts.get(&path) {
            return Ok(text.clone());
        }
        let text = read_text(&self.root, &path)?;
        loaded.texts.insert(path, text.clone());
        Ok(text)
    }
}

fn non_empty<'r>(reference: &'r str, what: &str) -> Result<&'r str, String> {
    match reference.trim() {
        "" => Err(format!("{what} needs a path")),
        r => Ok(r),
    }
}

/// Reads and validates the data document at project path `path`.
fn read_doc(root: &Path, path: &str) -> Result<DataDoc, String> {
    let text = std::fs::read_to_string(root.join(path))
        .map_err(|e| format!("data document {path}: {e}"))?;
    read_data_doc(&text).map_err(|e| format!("{path}: {e}"))
}

/// Reads the text file at project path `path` (checked to be project content).
fn read_text(root: &Path, path: &str) -> Result<String, String> {
    let file = check_content_path(root, path)?;
    let size = std::fs::metadata(&file)
        .map_err(|e| format!("text asset {path}: {e}"))?
        .len();
    if size > MAX_TEXT_BYTES {
        return Err(format!(
            "text asset {path} is {size} bytes; scripts read at most {MAX_TEXT_BYTES}"
        ));
    }
    let bytes = std::fs::read(&file).map_err(|e| format!("text asset {path}: {e}"))?;
    String::from_utf8(bytes).map_err(|_| format!("text asset {path} is not UTF-8 text"))
}

/// `path` as a file inside the project: relative, no `..`, no hidden folder (the engine's
/// `.concordia` data), and not leaving the project through a link.
fn check_content_path(root: &Path, path: &str) -> Result<PathBuf, String> {
    concordia_command::check_document_path(path)?;
    if path.split('/').any(|part| part.starts_with('.')) {
        return Err(format!(
            "{path:?} is not project content (a hidden file or folder)"
        ));
    }
    let file = root.join(path);
    let inside = match (root.canonicalize(), file.canonicalize()) {
        (Ok(root), Ok(file)) => file.starts_with(root),
        (_, Err(e)) => return Err(format!("text asset {path}: {e}")),
        (Err(e), _) => return Err(format!("project folder: {e}")),
    };
    match inside {
        true => Ok(file),
        false => Err(format!("{path:?} leaves the project")),
    }
}
