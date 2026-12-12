//! Data documents for gameplay scripts (M21 21.34): the play world's `DataService`, Unreal's
//! `UAssetManager` loading a data asset by its soft object path. A script names a `.data.ron`
//! by its project path, or by the path it was imported from (Godot's `load("res://….tres")`):
//! the first such lookup indexes every data document's `source` (the asset registry). Documents
//! are read once per play session and kept; content is fixed during play, so replays read the
//! same data.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use concordia_script_protocol::data::DataDoc;
use concordia_script_protocol::query::DataService;

use crate::data_doc::read_data_doc;

/// The data document file suffix.
const SUFFIX: &str = ".data.ron";

/// Reads a project's data documents for scripts.
#[derive(Debug)]
pub struct ScriptData {
    root: PathBuf,
    state: Mutex<Loaded>,
}

/// What a session has read so far.
#[derive(Debug, Default)]
struct Loaded {
    /// Documents by project path.
    docs: BTreeMap<String, DataDoc>,
    /// Source keys → project path (or why the key is ambiguous); built on the first source lookup.
    sources: Option<BTreeMap<String, Result<String, String>>>,
}

impl ScriptData {
    /// A service over the project at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            state: Mutex::new(Loaded::default()),
        }
    }

    /// The project path `reference` names.
    fn resolve(&self, loaded: &mut Loaded, reference: &str) -> Result<String, String> {
        if reference.ends_with(SUFFIX) {
            concordia_command::check_document_path(reference)?;
            return Ok(reference.to_owned());
        }
        let Loaded { docs, sources } = loaded;
        let sources = sources.get_or_insert_with(|| index(&self.root, docs));
        match sources.get(source_key(reference)) {
            Some(found) => found.clone(),
            None => Err(format!(
                "no data document was imported from {reference:?}; name a `.data.ron` path or \
                 import the resource"
            )),
        }
    }
}

impl DataService for ScriptData {
    fn data(&self, reference: &str) -> Result<DataDoc, String> {
        let reference = reference.trim();
        if reference.is_empty() {
            return Err("a data reference needs a path".into());
        }
        let mut loaded = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let path = self.resolve(&mut loaded, reference)?;
        if let Some(doc) = loaded.docs.get(&path) {
            return Ok(doc.clone());
        }
        let doc = read(&self.root, &path)?;
        loaded.docs.insert(path, doc.clone());
        Ok(doc)
    }
}

/// Reads and validates the data document at project path `path`.
fn read(root: &std::path::Path, path: &str) -> Result<DataDoc, String> {
    let text = std::fs::read_to_string(root.join(path))
        .map_err(|e| format!("data document {path}: {e}"))?;
    read_data_doc(&text).map_err(|e| format!("{path}: {e}"))
}

/// Every readable data document's source key → its project path; a key two documents share
/// is an error naming both. Unreadable documents are left out (loading them by path says why).
fn index(
    root: &std::path::Path,
    docs: &mut BTreeMap<String, DataDoc>,
) -> BTreeMap<String, Result<String, String>> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in crate::files::project_paths(root) {
        if !path.ends_with(SUFFIX) {
            continue;
        }
        let Ok(doc) = read(root, &path) else {
            continue;
        };
        if let Some(source) = &doc.source {
            found
                .entry(source_key(source).to_owned())
                .or_default()
                .push(path.clone());
        }
        docs.insert(path, doc);
    }
    found
        .into_iter()
        .map(|(key, paths)| {
            let entry = match paths.as_slice() {
                [one] => Ok(one.clone()),
                many => Err(format!(
                    "{key:?} names more than one data document ({}); load one by its \
                     `.data.ron` path",
                    many.join(", ")
                )),
            };
            (key, entry)
        })
        .collect()
}

/// A source path without its schemes: `godot:res://items/sword.tres`, `res://items/sword.tres`
/// and `items/sword.tres` share the key `items/sword.tres`.
pub(crate) fn source_key(source: &str) -> &str {
    let mut s = source.trim();
    while let Some((scheme, rest)) = s.split_once(':') {
        let is_scheme = !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !is_scheme {
            break;
        }
        s = rest.trim_start_matches('/');
    }
    s
}
