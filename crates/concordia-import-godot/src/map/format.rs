//! The `godot` import format: a Godot 4 project folder → an interchange document.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use concordia_import_model::OutlineReader;
use concordia_interchange::{
    CURRENT_VERSION, ImportReport, IxCoordSys, IxDocument, IxError, IxFormat, IxPhysicsSettings,
    IxScene, IxSource, ReportCategory, ReportEntry, Severity, SourceRef,
};

use super::model_scene::model_scene;
use super::physics_layers::layer_pairs;
use super::project_mapper::{ProjectMapper, ProjectView};
use super::registry::{MapperRegistry, NodeMapper};
use super::scene::{SceneExtras, entry, map_scene};
use super::table::{NodeEntry, NodeTable, TableError};
use super::view::{MapContext, PhysicsDefaults};
use crate::document::{DocumentKind, ResourceDocument};
use crate::instance::{SceneLibrary, flatten};
use crate::project::{DisplaySettings, ProjectSettings};
use crate::res_path::ResPath;
use crate::text::GodotVariant;
use crate::uid::{UidIndex, project_files};

/// Reads Godot 4 projects for `import.*` and `concordia import godot`.
#[derive(Clone)]
pub struct GodotFormat {
    outlines: Vec<Arc<dyn OutlineReader>>,
    table: NodeTable,
    mappers: MapperRegistry,
    projects: Vec<Arc<dyn ProjectMapper>>,
}

impl std::fmt::Debug for GodotFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GodotFormat")
            .field("table", &self.table.nodes.len())
            .field("mappers", &self.mappers)
            .finish()
    }
}

impl GodotFormat {
    /// The standard table and mappers; `outlines` read the models scenes instance.
    pub fn new(outlines: Vec<Arc<dyn OutlineReader>>) -> Result<Self, TableError> {
        Ok(Self {
            outlines,
            table: NodeTable::standard()?,
            mappers: MapperRegistry::standard(),
            projects: super::world::project_mappers(),
        })
    }

    /// Adds a project mapper (files no node owns), run after the scenes in order.
    pub fn with_project_mapper(mut self, mapper: Arc<dyn ProjectMapper>) -> Self {
        self.projects.push(mapper);
        self
    }

    /// Adds a mapper (5.5 and 5.6 register theirs here).
    pub fn with_mapper(mut self, mapper: Arc<dyn NodeMapper>) -> Self {
        self.mappers = self.mappers.with(mapper);
        self
    }

    /// Adds table entries (replacing entries of the same type).
    pub fn with_entries(
        mut self,
        entries: impl IntoIterator<Item = NodeEntry>,
    ) -> Result<Self, TableError> {
        self.table.extend(entries)?;
        Ok(self)
    }

    /// The node table in use.
    pub fn table(&self) -> &NodeTable {
        &self.table
    }

    /// The registered mappers.
    pub fn mappers(&self) -> &MapperRegistry {
        &self.mappers
    }
}

impl IxFormat for GodotFormat {
    fn name(&self) -> &'static str {
        "godot"
    }

    fn describe(&self) -> &'static str {
        "a Godot 4 project folder (project.godot): its scenes, nodes and instanced models"
    }

    fn read(&self, source: &Path) -> Result<IxDocument, IxError> {
        let settings = read_project(source)?;
        let mut report = Vec::new();
        let mut library = SceneLibrary {
            uids: scan_uids(source, &mut report)?,
            ..SceneLibrary::default()
        };
        let files = project_files(source);
        let scenes = read_scenes(source, &files, &mut library, &mut report);
        read_resources(source, &files, &mut library, &mut report);
        let models = self.read_models(source, &files, &mut library, &mut report);
        let display = settings.display().unwrap_or_else(|e| {
            report.push(entry(
                Severity::Approximated,
                ReportCategory::Document,
                SourceRef {
                    file: "res://project.godot".into(),
                    object: String::new(),
                    property_path: "display".into(),
                },
                "display",
                format!("{e}; UI canvases use Godot's defaults"),
            ));
            DisplaySettings::default()
        });
        let ctx = MapContext {
            sources: &[],
            library: &library,
            models: &models,
            table: &self.table,
            physics: physics_defaults(&settings),
            display: &display,
        };
        let mut extras = SceneExtras::default();
        let mut ix_scenes = Vec::new();
        for path in &scenes {
            if let Some(s) = self.scene(path, &ctx, &mut extras) {
                ix_scenes.push(s);
            }
        }
        report.append(&mut extras.entries);
        let mut doc = document(&settings, ix_scenes, extras, report);
        let project = ProjectView {
            root: source,
            settings: &settings,
            library: &library,
            ctx: &ctx,
        };
        for mapper in &self.projects {
            mapper.map(&project, &mut doc);
        }
        doc.report.finish();
        Ok(doc)
    }
}

impl GodotFormat {
    /// One scene, flattened and mapped; a scene that can't flatten is reported.
    fn scene(
        &self,
        path: &ResPath,
        ctx: &MapContext<'_>,
        extras: &mut SceneExtras,
    ) -> Option<IxScene> {
        let doc = ctx.library.scenes.get(path)?;
        match flatten(path, doc, ctx.library) {
            Ok(flat) => {
                let scene_ctx = MapContext {
                    sources: &flat.sources,
                    ..*ctx
                };
                Some(map_scene(path, &flat, &scene_ctx, &self.mappers, extras))
            }
            Err(e) => {
                extras.entries.push(blocked(
                    path,
                    "scene",
                    format!("{e}; the scene is not imported"),
                ));
                None
            }
        }
    }

    /// Every model file a reader knows, as Godot's importer would make it a scene.
    fn read_models(
        &self,
        root: &Path,
        files: &[std::path::PathBuf],
        library: &mut SceneLibrary,
        report: &mut Vec<ReportEntry>,
    ) -> BTreeSet<ResPath> {
        let mut models = BTreeSet::new();
        for file in files {
            let Some(reader) = self.reader_for(file) else {
                continue;
            };
            let Some(path) = ResPath::from_fs(root, file) else {
                continue;
            };
            let outline = std::fs::read(file)
                .map_err(|e| e.to_string())
                .and_then(|bytes| reader.outline(&bytes));
            let outline = outline.unwrap_or_else(|e| {
                report.push(blocked(
                    &path,
                    "model",
                    format!("{e}; instances of it are empty"),
                ));
                Default::default()
            });
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
            match ResourceDocument::parse(&model_scene(stem, &outline)) {
                Ok(doc) => {
                    library.scenes.insert(path.clone(), doc);
                    models.insert(path);
                }
                Err(e) => report.push(blocked(
                    &path,
                    "model",
                    format!("its node names don't form a scene: {e}"),
                )),
            }
        }
        models
    }

    fn reader_for(&self, file: &Path) -> Option<&Arc<dyn OutlineReader>> {
        let ext = file.extension()?.to_str()?.to_ascii_lowercase();
        self.outlines
            .iter()
            .find(|r| r.outline_extensions().contains(&ext.as_str()))
    }
}

fn read_project(source: &Path) -> Result<ProjectSettings, IxError> {
    let path = source.join("project.godot");
    let text = std::fs::read_to_string(&path).map_err(|e| IxError::Source {
        path: path.display().to_string(),
        reason: format!("{e} (a Godot project folder has a project.godot)"),
    })?;
    ProjectSettings::parse(&text).map_err(|e| IxError::Source {
        path: path.display().to_string(),
        reason: e.to_string(),
    })
}

fn scan_uids(source: &Path, report: &mut Vec<ReportEntry>) -> Result<UidIndex, IxError> {
    let scan = UidIndex::scan(source).map_err(|e| IxError::Source {
        path: source.display().to_string(),
        reason: e.to_string(),
    })?;
    for issue in scan.issues {
        let file = ResPath::from_fs(source, &issue.file)
            .map_or_else(|| issue.file.display().to_string(), |p| p.to_string());
        report.push(entry(
            Severity::Approximated,
            ReportCategory::Document,
            SourceRef {
                file,
                object: String::new(),
                property_path: String::new(),
            },
            "uid",
            format!("{}; references by this uid resolve by path", issue.problem),
        ));
    }
    Ok(scan.index)
}

/// Parses every `.tres` into the library; one that doesn't parse is reported.
fn read_resources(
    root: &Path,
    files: &[std::path::PathBuf],
    library: &mut SceneLibrary,
    report: &mut Vec<ReportEntry>,
) {
    for file in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "tres"))
    {
        let Some(path) = ResPath::from_fs(root, file) else {
            continue;
        };
        let parsed = std::fs::read_to_string(file)
            .map_err(|e| e.to_string())
            .and_then(|t| ResourceDocument::parse(&t).map_err(|e| e.to_string()));
        match parsed {
            Ok(doc) => {
                library.resources.insert(path, doc);
            }
            Err(e) => report.push(blocked(
                &path,
                "resource",
                format!("{e}; nothing reads this resource"),
            )),
        }
    }
}

/// Parses every `.tscn`; returns the scene paths, sorted.
fn read_scenes(
    root: &Path,
    files: &[std::path::PathBuf],
    library: &mut SceneLibrary,
    report: &mut Vec<ReportEntry>,
) -> Vec<ResPath> {
    let mut out = Vec::new();
    for file in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "tscn"))
    {
        let Some(path) = ResPath::from_fs(root, file) else {
            continue;
        };
        let parsed = std::fs::read_to_string(file)
            .map_err(|e| e.to_string())
            .and_then(|t| ResourceDocument::parse(&t).map_err(|e| e.to_string()));
        match parsed {
            Ok(doc) if doc.header.kind == DocumentKind::Scene => {
                library.scenes.insert(path.clone(), doc);
                out.push(path);
            }
            Ok(_) => report.push(blocked(&path, "scene", "a .tscn that is not a scene")),
            Err(e) => report.push(blocked(
                &path,
                "scene",
                format!("{e}; the scene is not imported"),
            )),
        }
    }
    out.sort();
    out
}

fn physics_defaults(settings: &ProjectSettings) -> PhysicsDefaults {
    let get = |key: &str, default: f64| match settings.get(key).map(|p| &p.value) {
        Some(GodotVariant::Float(f)) if f.is_finite() => *f,
        Some(GodotVariant::Int(i)) => *i as f64,
        _ => default,
    };
    let d = PhysicsDefaults::default();
    PhysicsDefaults {
        linear_damp: get("physics/3d/default_linear_damp", d.linear_damp),
        angular_damp: get("physics/3d/default_angular_damp", d.angular_damp),
    }
}

/// The engine version the project was saved for (`config/features`), e.g. "4.7".
fn engine_version(settings: &ProjectSettings) -> String {
    match settings
        .get("application/config/features")
        .map(|p| &p.value)
    {
        Some(GodotVariant::PackedStringArray(features)) => features
            .iter()
            .find(|f| f.starts_with(|c: char| c.is_ascii_digit()))
            .cloned()
            .unwrap_or_else(|| "4".to_owned()),
        _ => "4".to_owned(),
    }
}

fn document(
    settings: &ProjectSettings,
    scenes: Vec<IxScene>,
    extras: SceneExtras,
    mut entries: Vec<ReportEntry>,
) -> IxDocument {
    let mut assets: BTreeMap<String, _> = BTreeMap::new();
    for a in extras.assets {
        assets.entry(a.id.to_string()).or_insert(a);
    }
    let mut scripts = extras.scripts;
    scripts.sort_by(|a, b| a.unit_id.cmp(&b.unit_id));
    scripts.dedup_by(|a, b| a.unit_id == b.unit_id);
    let (layer_pairs, pair_entries) = layer_pairs(&extras.collision);
    entries.extend(pair_entries);
    let mut report = ImportReport::default();
    for e in entries {
        report.push(e);
    }
    report.finish();
    IxDocument {
        schema_version: CURRENT_VERSION.to_owned(),
        source: IxSource::Godot {
            engine_version: engine_version(settings),
        },
        coordinate_system: IxCoordSys::GODOT,
        assets: assets.into_values().collect(),
        textures: Vec::new(),
        materials: Vec::new(),
        skeletons: Vec::new(),
        animations: Vec::new(),
        anim_controllers: Vec::new(),
        prefabs: Vec::new(),
        scenes,
        physics: IxPhysicsSettings {
            layer_pairs,
            ..IxPhysicsSettings::default()
        },
        scripts,
        traces: Vec::new(),
        audio_buses: Vec::new(),
        ui_themes: Vec::new(),
        data: Vec::new(),
        report,
    }
}

fn blocked(path: &ResPath, feature: &str, message: impl Into<String>) -> ReportEntry {
    entry(
        Severity::Blocked,
        ReportCategory::Document,
        SourceRef {
            file: path.to_string(),
            object: String::new(),
            property_path: String::new(),
        },
        feature,
        message,
    )
}
