//! The cook (M19 19.3): the derived data a game loads, reached from its manifest's scenes.
//!
//! Reach rules:
//! - **Roots:** `[scene] main`, every manifest string naming a project file, the string
//!   literals of each `[[scripts.module]]`'s sources, and every asset registry file and the
//!   files it lists (what scripts load by name).
//! - **A file with a sidecar** is an imported asset: its artifacts ship (imported again first
//!   when stale), its source doesn't. Its source text and its artifacts' `asset:` references
//!   are followed.
//! - **Any other file** (scenes, templates, graphs, input maps) ships as is, and its string
//!   literals are followed: `asset:` references, project paths, `res://` sources the registries
//!   know, and template names.
//! - **Constant effect descriptions** in a module's sources and in shipped text (what scripts pass
//!   to `create_effect`) are lowered to effect artifacts: what they name ships, and the shader
//!   contributor compiles their kernels.
//! - **Plugins:** the shipped ones' manifests, assets, lock entries and the project folders they
//!   may read (`crate::plugins`).
//! - **Editor-only files never ship:** hidden folders (`.claude`, `.concordia`), the Studio
//!   folder, sidecars, module builds (`crate::code` packs them), plugins that don't ship, and the
//!   manifest's `[studio]`, `[gen]`, `[import]`, `[package]` and module `source`s.

mod code;
mod effects;
mod scan;
mod strip;

pub(crate) use code::CodeContributor;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use concordia_assets::{
    ASSET_INDEX_ENTRY, AssetDb, AssetRef, PackedAsset, PackedAssets, REGISTRY_FILE, Sidecar,
    artifact_entry, file_entry, project_paths, read_data_doc, read_registry, source_key,
};
use concordia_core::id::AssetId;
use concordia_evolve::{EVOLVE_LOCK, EVOLVE_TOML};

use crate::error::{MissingVariant, PackageError, io};
use crate::pack::{Entries, check_name};
use crate::plugins::{Plugins, ShippedPlugin};

/// The manifest's file name.
const MANIFEST: &str = "concordia.toml";

/// Where project templates live, and their suffix (`concordia-terra-sim`'s catalog).
const TEMPLATE_DIR: &str = "templates/";
const TEMPLATE_SUFFIX: &str = ".template.ron";
const DATA_SUFFIX: &str = ".data.ron";
const EFFECT_SUFFIX: &str = ".vfx.ron";

/// Adds entries the asset walk can't find (19.2's precompiled shaders): called once the reach
/// is known, with the database the cook used.
pub trait CookContributor {
    /// Its name, for errors.
    fn name(&self) -> &str;
    /// The entries to add; their names may not start with `file/` or `asset/`.
    fn contribute(&self, reach: &Reach, db: &mut AssetDb) -> Result<Entries, ContributeError>;
}

/// Why a [`CookContributor`] couldn't add its entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContributeError {
    /// Shader variants the game needs don't compile: every one, not only the first.
    MissingVariants(Vec<MissingVariant>),
    /// Anything else.
    Failed(String),
}

impl From<String> for ContributeError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

/// An effect a constant describes, as the effect importer would write it.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptEffect {
    /// The first file holding the description.
    pub origin: String,
    /// The effect artifact.
    pub artifact: Vec<u8>,
}

/// What the cook reached.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reach {
    /// Project files shipped as is, project-relative.
    pub files: BTreeSet<String>,
    /// Imported assets shipped as derived data.
    pub assets: PackedAssets,
    /// Files a reference named that were left out as editor-only.
    pub stripped: BTreeSet<String>,
    /// Effects described by constants in scripts and data, each once.
    pub script_effects: Vec<ScriptEffect>,
    /// Problems that didn't stop the cook (a module's missing build, an unknown asset).
    pub warnings: Vec<String>,
}

/// The cook's output: the base pack's entries and what they hold.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cooked {
    /// Entries by name.
    pub entries: Entries,
    /// What was reached.
    pub reach: Reach,
    /// The game's name (`[project] name`).
    pub game: String,
    /// The entry scene (`[scene] main`).
    pub entry_scene: String,
}

impl Cooked {
    /// Total uncompressed bytes of every entry.
    pub fn bytes(&self) -> u64 {
        self.entries.values().map(|b| b.len() as u64).sum()
    }
}

/// Cooks the project at `root`, whose assets `db` holds (opened with the project's importers).
pub fn cook(
    root: &Path,
    db: &mut AssetDb,
    contributors: &[&dyn CookContributor],
) -> Result<Cooked, PackageError> {
    let path = root.join(MANIFEST);
    let text = std::fs::read_to_string(&path).map_err(|e| io(&path, e))?;
    let manifest: toml::Table =
        toml::from_str(&text).map_err(|e| PackageError::Cook(format!("{MANIFEST}: {e}")))?;
    let entry_scene = manifest
        .get("scene")
        .and_then(|s| s.get("main"))
        .and_then(|m| m.as_str())
        .ok_or_else(|| PackageError::Cook(format!("{MANIFEST} has no [scene] main to start from")))?
        .to_owned();
    let game = manifest
        .get("project")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or_default()
        .to_owned();
    let plugins = Plugins::open(root, &manifest)?;
    let mut walk = Walk::new(root, db, &manifest, &plugins);
    walk.push_file(&entry_scene);
    walk.roots(&manifest, &plugins);
    walk.plugin_files(&plugins)?;
    walk.run()?;
    let Walk {
        mut entries,
        mut reach,
        ..
    } = walk;
    entries.insert(
        file_entry(MANIFEST),
        strip::player_manifest(&manifest, &plugins)?.into_bytes(),
    );
    reach.files.insert(MANIFEST.to_owned());
    let index = reach.assets.encode().map_err(|e| PackageError::Asset {
        context: ASSET_INDEX_ENTRY.into(),
        source: e,
    })?;
    entries.insert(ASSET_INDEX_ENTRY.to_owned(), index);
    for contributor in contributors {
        add_contributed(&mut entries, *contributor, &reach, db)?;
    }
    Ok(Cooked {
        entries,
        reach,
        game,
        entry_scene,
    })
}

/// Adds `contributor`'s entries, refusing bad, reserved or clashing names.
fn add_contributed(
    entries: &mut Entries,
    contributor: &dyn CookContributor,
    reach: &Reach,
    db: &mut AssetDb,
) -> Result<(), PackageError> {
    let name = contributor.name();
    let added = contributor.contribute(reach, db).map_err(|e| match e {
        ContributeError::MissingVariants(missing) => PackageError::MissingVariants(missing),
        ContributeError::Failed(e) => PackageError::Cook(format!("{name}: {e}")),
    })?;
    for (entry, bytes) in added {
        check_name(&entry)?;
        let reserved =
            entry.starts_with("file/") || entry.starts_with("asset/") || entry == ASSET_INDEX_ENTRY;
        if reserved || entries.contains_key(&entry) {
            return Err(PackageError::Cook(format!(
                "{name} adds {entry:?}, a name the cook already uses"
            )));
        }
        entries.insert(entry, bytes);
    }
    Ok(())
}

/// Something to ship.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Node {
    /// A project file (project-relative).
    File(String),
    /// An imported asset.
    Asset(AssetId),
}

/// The walk's state.
struct Walk<'a> {
    root: &'a Path,
    db: &'a mut AssetDb,
    editor_only: strip::EditorOnly,
    /// Template names to their files.
    templates: BTreeMap<String, String>,
    /// Source keys (`items/sword.tres`) to project files: registries and data documents.
    sources: BTreeMap<String, String>,
    /// Registry files.
    registries: Vec<String>,
    queue: VecDeque<Node>,
    seen: BTreeSet<Node>,
    entries: Entries,
    reach: Reach,
}

impl<'a> Walk<'a> {
    fn new(root: &'a Path, db: &'a mut AssetDb, manifest: &toml::Table, plugins: &Plugins) -> Self {
        let mut walk = Self {
            root,
            db,
            editor_only: strip::EditorOnly::new(manifest, plugins, module_builds(manifest)),
            templates: BTreeMap::new(),
            sources: BTreeMap::new(),
            registries: Vec::new(),
            queue: VecDeque::new(),
            seen: BTreeSet::new(),
            entries: Entries::new(),
            reach: Reach::default(),
        };
        walk.index_project();
        walk
    }

    /// Finds the project's templates, registries and data documents' sources.
    fn index_project(&mut self) {
        for rel in project_paths(self.root) {
            if self.editor_only.covers(&rel) {
                continue;
            }
            if let Some(name) = rel
                .strip_prefix(TEMPLATE_DIR)
                .and_then(|r| r.strip_suffix(TEMPLATE_SUFFIX))
            {
                let stem = name.rsplit('/').next().unwrap_or(name);
                self.templates.insert(stem.to_owned(), rel.clone());
            } else if rel == REGISTRY_FILE || rel.ends_with(&format!("/{REGISTRY_FILE}")) {
                self.index_registry(&rel);
            } else if rel.ends_with(DATA_SUFFIX) {
                self.index_data_doc(&rel);
            }
        }
    }

    fn index_registry(&mut self, rel: &str) {
        let text = std::fs::read_to_string(self.root.join(rel)).unwrap_or_default();
        match read_registry(&text) {
            Ok(doc) => {
                for e in doc.entries {
                    self.sources.insert(e.key().to_owned(), e.path);
                }
                self.registries.push(rel.to_owned());
            }
            Err(e) => self.reach.warnings.push(format!("{rel}: {e}")),
        }
    }

    fn index_data_doc(&mut self, rel: &str) {
        let text = std::fs::read_to_string(self.root.join(rel)).unwrap_or_default();
        if let Some(source) = read_data_doc(&text).ok().and_then(|d| d.source) {
            self.sources
                .entry(source_key(&source).to_owned())
                .or_insert_with(|| rel.to_owned());
        }
    }

    /// The manifest's file names, the scripts' literals and the registries.
    fn roots(&mut self, manifest: &toml::Table, plugins: &Plugins) {
        let shipped: toml::Table = strip::player_manifest(manifest, plugins)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        let mut strings = Vec::new();
        collect_strings(&toml::Value::Table(shipped), &mut strings);
        for s in strings {
            self.push_literal(&s);
        }
        self.script_roots(manifest);
        for rel in self.registries.clone() {
            self.push_file(&rel);
        }
        for rel in self.sources.values().cloned().collect::<Vec<_>>() {
            self.push_file(&rel);
        }
    }

    /// Each gameplay module: its build (warned about when missing) and its sources' literals.
    fn script_roots(&mut self, manifest: &toml::Table) {
        let modules = script_modules(manifest);
        let paths = project_paths(self.root);
        for module in modules {
            let path = module
                .get("path")
                .and_then(|p| p.as_str())
                .unwrap_or_default();
            let file = module_file(&module, path);
            let graph = module.get("kind").and_then(|k| k.as_str()) == Some("graph");
            match self.root.join(&file).is_file() {
                true if graph => self.push_file(&file),
                true => {}
                false => self
                    .reach
                    .warnings
                    .push(format!("[[scripts.module]] {path:?} is not built")),
            }
            let Some(source) = module.get("source").and_then(|s| s.as_str()) else {
                continue;
            };
            let source = source.trim_end_matches('/');
            let prefix = format!("{source}/");
            for rel in paths
                .iter()
                .filter(|p| *p == source || p.starts_with(&prefix))
            {
                let Ok(text) = std::fs::read_to_string(self.root.join(rel)) else {
                    continue;
                };
                for literal in scan::string_literals(&text) {
                    self.push_literal(&literal);
                    self.included_effect(rel, &literal);
                }
                self.lower_effects(rel, &text);
            }
        }
    }

    /// Lowers the effects `text` (from the file `origin`) describes, and reaches their assets.
    fn lower_effects(&mut self, origin: &str, text: &str) {
        for described in effects::described_effects(text) {
            let artifact = match described {
                Ok(artifact) => artifact,
                Err(e) => {
                    self.reach.warnings.push(format!(
                        "{origin}: an effect description isn't a valid constant ({e}); if the \
                         game builds it at run time, its shaders won't be in the package"
                    ));
                    continue;
                }
            };
            for dep in scan::asset_ids_in(&artifact) {
                self.push(Node::Asset(dep));
            }
            let effects = &mut self.reach.script_effects;
            if effects.iter().all(|e| e.artifact != artifact) {
                effects.push(ScriptEffect {
                    origin: origin.to_owned(),
                    artifact,
                });
            }
        }
    }

    /// Lowers the `.vfx.ron` file the source `rel` includes as `literal`, relative to itself.
    fn included_effect(&mut self, rel: &str, literal: &str) {
        if !literal.ends_with(EFFECT_SUFFIX) {
            return;
        }
        let dir = self.root.join(rel).parent().map(|d| d.join(literal));
        let Some(path) = dir.and_then(|p| p.canonicalize().ok()) else {
            return;
        };
        let inside = self
            .root
            .canonicalize()
            .is_ok_and(|root| path.starts_with(root));
        if inside && let Ok(text) = std::fs::read_to_string(&path) {
            self.lower_effects(rel, &text);
        }
    }

    /// The shipped plugins' manifests and content, the folders they may read, and their lock.
    fn plugin_files(&mut self, plugins: &Plugins) -> Result<(), PackageError> {
        self.reach.warnings.extend(plugins.warnings.iter().cloned());
        let Some(lock) = plugins.lock_text() else {
            return Ok(());
        };
        self.ship(EVOLVE_LOCK, lock.into_bytes());
        let paths = project_paths(self.root);
        for plugin in &plugins.shipped {
            self.ship_plugin_file(plugin, EVOLVE_TOML)?;
            for rel in plugin.content() {
                match plugin.in_project {
                    true => self.push_file(&format!("{}/{rel}", plugin.dir)),
                    false => self.ship_plugin_file(plugin, &rel)?,
                }
            }
            for dir in plugin.readable() {
                for rel in paths.iter().filter(|p| strip::within(p, &dir)) {
                    self.push_file(rel);
                }
            }
        }
        Ok(())
    }

    /// Ships `plugin`'s file `rel` (relative to its folder) as it is.
    fn ship_plugin_file(&mut self, plugin: &ShippedPlugin, rel: &str) -> Result<(), PackageError> {
        let path = plugin.plugin.dir.join(rel);
        let bytes = std::fs::read(&path).map_err(|e| io(&path, e))?;
        self.follow_text(rel, &bytes);
        self.ship(&format!("{}/{rel}", plugin.dir), bytes);
        Ok(())
    }

    fn ship(&mut self, rel: &str, bytes: Vec<u8>) {
        self.entries.insert(file_entry(rel), bytes);
        self.reach.files.insert(rel.to_owned());
    }

    /// Follows `literal` if it names an asset, a project file, a known source or a template.
    fn push_literal(&mut self, literal: &str) {
        if literal.starts_with("asset:") {
            match literal.parse::<AssetRef>().ok().and_then(|r| r.id()) {
                Some(id) => self.push(Node::Asset(id)),
                None => self
                    .reach
                    .warnings
                    .push(format!("{literal:?} is not a valid asset reference")),
            }
            return;
        }
        if literal.contains(['\n', '\0']) {
            return;
        }
        let key = source_key(literal);
        if let Some(rel) = self.sources.get(key).cloned() {
            return self.push_file(&rel);
        }
        if let Some(rel) = self.templates.get(literal).cloned() {
            return self.push_file(&rel);
        }
        let rel = literal.strip_prefix("res://").unwrap_or(literal);
        if is_relative(rel) && self.root.join(rel).is_file() {
            self.push_file(rel);
        }
    }

    fn push_file(&mut self, rel: &str) {
        self.push(Node::File(rel.replace('\\', "/")));
    }

    fn push(&mut self, node: Node) {
        if self.seen.insert(node.clone()) {
            self.queue.push_back(node);
        }
    }

    fn run(&mut self) -> Result<(), PackageError> {
        while let Some(node) = self.queue.pop_front() {
            match node {
                Node::File(rel) => self.visit_file(&rel)?,
                Node::Asset(id) => self.visit_asset(id)?,
            }
        }
        Ok(())
    }

    fn visit_file(&mut self, rel: &str) -> Result<(), PackageError> {
        if rel == MANIFEST {
            return Ok(());
        }
        if self.editor_only.covers(rel) || !is_relative(rel) {
            self.reach.stripped.insert(rel.to_owned());
            return Ok(());
        }
        if let Some(id) = self.db.id_at(Path::new(rel)) {
            self.push(Node::Asset(id));
            return Ok(());
        }
        let path = self.root.join(rel);
        let bytes = std::fs::read(&path).map_err(|e| io(&path, e))?;
        self.follow_text(rel, &bytes);
        self.ship(rel, bytes);
        Ok(())
    }

    fn visit_asset(&mut self, id: AssetId) -> Result<(), PackageError> {
        let Some(rel) = self
            .db
            .path_of(id)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
        else {
            self.reach
                .warnings
                .push(format!("asset:{id} is referenced but no sidecar names it"));
            return Ok(());
        };
        if self.editor_only.covers(&rel) {
            self.reach.stripped.insert(rel);
            return Ok(());
        }
        let context = |what: &str| format!("{what} {rel} (asset:{id})");
        let artifacts = self.db.artifact_list(id).map_err(|e| PackageError::Asset {
            context: context("importing"),
            source: e,
        })?;
        let mut packed = PackedAsset {
            path: rel.clone(),
            sub_assets: self.sub_assets(&rel),
            ..PackedAsset::default()
        };
        for (sub, kind) in artifacts {
            let reference = AssetRef::Asset {
                id,
                sub: (!sub.is_empty()).then(|| sub.clone()),
            };
            let (_, bytes) =
                self.db
                    .load_artifact(&reference)
                    .map_err(|e| PackageError::Asset {
                        context: context("loading"),
                        source: e,
                    })?;
            for dep in scan::asset_ids_in(&bytes) {
                self.push(Node::Asset(dep));
            }
            self.entries.insert(artifact_entry(id, &sub), bytes);
            packed.artifacts.insert(sub, kind);
        }
        if let Ok(source) = std::fs::read(self.root.join(&rel)) {
            self.follow_text(&rel, &source);
        }
        self.reach.assets.assets.insert(id, packed);
        Ok(())
    }

    /// The sub-asset ids `rel`'s sidecar records (none when it can't be read).
    fn sub_assets(&self, rel: &str) -> BTreeMap<String, AssetId> {
        Sidecar::read(&Sidecar::path_for(&self.root.join(rel)))
            .map(|s| s.sub_assets)
            .unwrap_or_default()
    }

    /// Follows the string literals of `rel`'s `bytes`, and lowers the effects they describe, when
    /// they are UTF-8 text.
    fn follow_text(&mut self, rel: &str, bytes: &[u8]) {
        if let Ok(text) = std::str::from_utf8(bytes) {
            for literal in scan::string_literals(text) {
                self.push_literal(&literal);
            }
            if !rel.ends_with(EFFECT_SUFFIX) {
                self.lower_effects(rel, text);
            }
        }
    }
}

/// The manifest's `[[scripts.module]]` entries.
fn script_modules(manifest: &toml::Table) -> Vec<toml::Value> {
    manifest
        .get("scripts")
        .and_then(|s| s.get("module"))
        .and_then(|m| m.as_array())
        .cloned()
        .unwrap_or_default()
}

/// The WASM and native modules' build files, as the manifest names them and as they are on disk.
fn module_builds(manifest: &toml::Table) -> BTreeSet<String> {
    script_modules(manifest)
        .iter()
        .filter(|m| m.get("kind").and_then(|k| k.as_str()) != Some("graph"))
        .filter_map(|m| Some((m, m.get("path")?.as_str()?)))
        .flat_map(|(m, path)| [path.to_owned(), module_file(m, path)])
        .collect()
}

/// The file a `[[scripts.module]]` loads (a native library gets the platform's extension).
fn module_file(module: &toml::Value, path: &str) -> String {
    let kind = match module.get("kind").and_then(|k| k.as_str()) {
        Some("native") => concordia_scripting::ScriptKind::Native,
        Some("graph") => concordia_scripting::ScriptKind::Graph,
        _ => concordia_scripting::ScriptKind::Wasm,
    };
    let entry = concordia_scripting::ScriptEntry {
        kind,
        path: PathBuf::from(path),
        source: None,
    };
    entry.file().to_string_lossy().replace('\\', "/")
}

/// Every string in `value`, depth first.
fn collect_strings(value: &toml::Value, out: &mut Vec<String>) {
    match value {
        toml::Value::String(s) => out.push(s.clone()),
        toml::Value::Array(items) => items.iter().for_each(|v| collect_strings(v, out)),
        toml::Value::Table(table) => table.values().for_each(|v| collect_strings(v, out)),
        _ => {}
    }
}

/// Whether `rel` is a plain relative path: not absolute, no `..`, no empty segment.
pub(crate) fn is_relative(rel: &str) -> bool {
    let path = PathBuf::from(rel);
    !rel.is_empty()
        && !path.is_absolute()
        && !rel.starts_with('/')
        && path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}
