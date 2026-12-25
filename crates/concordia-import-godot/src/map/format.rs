//! The `godot` import format: a Godot 4 project folder → an interchange document.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use concordia_import_model::OutlineReader;
use concordia_interchange::license::{LicenseFinding, LicenseScan};
use concordia_interchange::{
    CURRENT_VERSION, ImportReport, IxComponent, IxCoordSys, IxDocument, IxError, IxFormat,
    IxPhysicsSettings, IxScene, IxScriptRef, IxSource, ReportCategory, ReportEntry, Severity,
    SourceRef,
};

use super::animated_params;
use super::format_settings::GodotSettings;
use super::import_params::{
    ModelSettings, model_settings, report_bake_fps, report_unmatched_materials,
};
use super::inventory::inventory;
use super::material::Materials;
use super::model_scene::{model_scene, unmatched_materials};
use super::project_mapper::{ProjectMapper, ProjectView};
use super::registry::{MapperRegistry, NodeMapper};
use super::scene::{SceneExtras, entry, map_scene};
use super::settings::{ProjectParts, project_parts};
use super::table::{NodeEntry, NodeTable, TableError};
use super::value::file_id;
use super::view::{MapContext, PhysicsDefaults};
use crate::document::{DocumentKind, ResourceDocument};
use crate::instance::{SceneLibrary, flatten};
use crate::project::ProjectSettings;
use crate::res_path::ResPath;
use crate::text::GodotVariant;
use crate::uid::{ProjectFiles, SkippedFolder, UidIndex, project_files};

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
        self.read_project(source, &GodotSettings::default())
    }

    fn read_with(
        &self,
        source: &Path,
        settings: Option<&serde_json::Value>,
    ) -> Result<IxDocument, IxError> {
        self.read_project(source, &GodotSettings::parse(settings)?)
    }

    fn license_evidence(
        &self,
        source: &Path,
        _: &LicenseScan,
    ) -> Result<Vec<LicenseFinding>, IxError> {
        Ok(super::license::evidence(source))
    }
}

impl GodotFormat {
    /// The project at `source`, read with the `[import.godot]` settings `import`.
    fn read_project(&self, source: &Path, import: &GodotSettings) -> Result<IxDocument, IxError> {
        let settings = read_project(source)?;
        let mut report = Vec::new();
        let ProjectFiles { files, skipped } = project_files(source);
        report_skipped(source, &skipped, &mut report);
        let mut library = SceneLibrary {
            uids: scan_uids(source, &files, &mut report),
            ..SceneLibrary::default()
        };
        let scenes = read_scenes(source, &files, &mut library, &mut report);
        let resources = read_resources(source, &files, &mut report);
        let models = self.read_models(source, &files, &mut library, &mut report);
        let res_files: Vec<ResPath> = files
            .iter()
            .filter_map(|f| ResPath::from_fs(source, f))
            .collect();
        let set_uniforms = super::world::set_uniforms::project(source, &res_files);
        let ctx = MapContext {
            root: source,
            sources: &[],
            library: &library,
            models: &models.keys().cloned().collect(),
            resources: &resources,
            table: &self.table,
            physics: physics_defaults(&settings),
            set_uniforms: Some(&set_uniforms),
        };
        let mut extras = SceneExtras::default();
        let mut ix_scenes = Vec::new();
        for path in &scenes {
            if let Some(s) = self.scene(path, &ctx, &mut extras) {
                ix_scenes.push(s);
            }
        }
        // Particle systems saved as resources, played by path (M21 21.47).
        super::world::nova_resources(&ctx, &mut extras);
        // Mesh resources scripts preload or name (M21 21.58).
        super::world::referenced::script_meshes(&ctx, &res_files, &mut extras);
        report.append(&mut extras.entries);
        let mut materials = materials(&ix_scenes, &extras.effects, &ctx);
        // Shaders scripts preload for materials they build (M21 21.45).
        for shader in super::world::referenced::script_shaders(source, &res_files) {
            materials.shader_file(&shader, &ctx);
        }
        // Shader code scripts hold in constants and compile with `Shader.new()` (M21 21.55).
        for (script, consts) in
            super::world::script_shaders::project_shader_constants(source, &res_files)
        {
            for c in consts {
                materials.shader_code(&script, &c.name, &c.code, &ctx);
            }
        }
        let decal_filter = super::settings::decal_filter(&settings, &mut report);
        for d in &extras.decals {
            materials.decal(d, decal_filter);
        }
        for t in &extras.sprite_textures {
            materials.sprite_texture(t);
        }
        animated_params::apply(
            &extras.animated_params,
            &mut ix_scenes,
            &mut materials.materials,
            &mut report,
        );
        let inventory = inventory(
            scenes.iter().filter_map(|s| library.scenes.get(s)),
            resources.values(),
            &files,
            &self.table,
        );
        let parts = project_parts(&settings);
        let mut doc = document(&settings, ix_scenes, extras, report);
        add_parts(&mut doc, parts, materials, inventory);
        let project = ProjectView {
            root: source,
            settings: &settings,
            ctx: &ctx,
            import,
        };
        for mapper in &self.projects {
            mapper.map(&project, &mut doc);
        }
        // After the mappers: models they add (a script's preload) get their settings too.
        apply_model_settings(&mut doc, &models);
        doc.report.finish();
        Ok(doc)
    }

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

    /// Every model file a reader knows, as Godot's importer would make it a scene (with its
    /// `.import` settings).
    fn read_models(
        &self,
        root: &Path,
        files: &[std::path::PathBuf],
        library: &mut SceneLibrary,
        report: &mut Vec<ReportEntry>,
    ) -> BTreeMap<ResPath, ModelSettings> {
        let mut models = BTreeMap::new();
        for file in files {
            let Some(reader) = self.reader_for(file) else {
                continue;
            };
            let Some(path) = ResPath::from_fs(root, file) else {
                continue;
            };
            let outline = std::fs::read(file)
                .map_err(|e| e.to_string())
                .and_then(|bytes| reader.outline_at(file, &bytes));
            let mut outline = outline.unwrap_or_else(|e| {
                report.push(blocked(
                    &path,
                    "model",
                    format!("{e}; instances of it are empty"),
                ));
                Default::default()
            });
            let mut settings = model_settings(root, &library.uids, &path, report);
            settings.animated = !outline.clips.is_empty();
            bake_root_scale(&mut outline, settings.root_scale);
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
            let unmatched = unmatched_materials(&outline, &settings.external_materials);
            report_unmatched_materials(&path, &unmatched, report);
            report_bake_fps(&path, &outline, &settings, report);
            let scene = model_scene(
                stem,
                &outline,
                &settings.loop_modes,
                &settings.external_materials,
            );
            match ResourceDocument::parse(&scene) {
                Ok(doc) => {
                    library.scenes.insert(path.clone(), doc);
                    models.insert(path, settings);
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

fn scan_uids(
    source: &Path,
    files: &[std::path::PathBuf],
    report: &mut Vec<ReportEntry>,
) -> UidIndex {
    let scan = UidIndex::scan_files(source, files);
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
    scan.index
}

/// One `Info` entry per folder left out of the project, as Godot leaves it out.
fn report_skipped(
    source: &Path,
    skipped: &[(std::path::PathBuf, SkippedFolder)],
    report: &mut Vec<ReportEntry>,
) {
    for (dir, why) in skipped {
        let folder = ResPath::from_fs(source, dir)
            .map_or_else(|| dir.display().to_string(), |p| format!("{p}/"));
        let (feature, message) = match why {
            SkippedFolder::GdIgnore => (
                "gdignore",
                "the folder has a .gdignore, so Godot skips it; it is not imported",
            ),
            SkippedFolder::NestedProject => (
                "nested_project",
                "the folder holds its own project.godot (a separate project); it is not imported",
            ),
        };
        report.push(entry(
            Severity::Info,
            ReportCategory::Document,
            SourceRef {
                file: folder,
                object: String::new(),
                property_path: String::new(),
            },
            feature,
            message,
        ));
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

/// Parses every resource file, text `.tres` and binary `.res` (M21 21.54), by path.
fn read_resources(
    root: &Path,
    files: &[std::path::PathBuf],
    report: &mut Vec<ReportEntry>,
) -> BTreeMap<ResPath, ResourceDocument> {
    let mut out = BTreeMap::new();
    for file in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "tres" || e == "res"))
    {
        let Some(path) = ResPath::from_fs(root, file) else {
            continue;
        };
        let parsed = std::fs::read(file)
            .map_err(|e| e.to_string())
            .and_then(|b| ResourceDocument::from_bytes(&b).map_err(|e| e.to_string()));
        match parsed {
            Ok(doc) if doc.header.kind == DocumentKind::Resource => {
                out.insert(path, doc);
            }
            Ok(_) => report.push(blocked(
                &path,
                "resource",
                "a resource file that is not a resource",
            )),
            Err(e) => report.push(blocked(
                &path,
                "resource",
                format!("{e}; what uses it gets nothing from it"),
            )),
        }
    }
    out
}

/// `nodes/root_scale`, baked into the model's top nodes as Godot's `apply_root_scale` does,
/// so an instance's own transform doesn't undo it.
fn bake_root_scale(outline: &mut concordia_import_model::ModelOutline, scale: f64) {
    if scale == 1.0 {
        return;
    }
    let s = scale as f32;
    let roots = outline.tree.roots.clone();
    for r in roots {
        if let Some(n) = outline.tree.nodes.get_mut(r) {
            n.transform.translation *= s;
            n.transform.scale *= s;
        }
    }
}

/// Every material the scenes and effect resources use, and every material resource file.
fn materials(
    scenes: &[IxScene],
    effects: &[concordia_interchange::IxEffect],
    ctx: &MapContext<'_>,
) -> Materials {
    let mut out = Materials::default();
    let components = || {
        scenes
            .iter()
            .flat_map(|s| &s.nodes)
            .flat_map(|n| &n.components)
    };
    // What meshes draw (an overlay draws over a mesh).
    let meshes: BTreeSet<&str> = components()
        .flat_map(|c| match c {
            IxComponent::MeshRenderer { materials, .. }
            | IxComponent::SkinnedMesh { materials, .. }
            | IxComponent::InstancedMesh { materials, .. } => materials.as_slice(),
            IxComponent::MaterialOverlay { material } => std::slice::from_ref(material),
            _ => &[],
        })
        .map(|m| m.as_str())
        .collect();
    let used = components().flat_map(|c| match c {
        IxComponent::MeshRenderer { materials, .. }
        | IxComponent::SkinnedMesh { materials, .. }
        | IxComponent::InstancedMesh { materials, .. } => materials.as_slice(),
        IxComponent::Particles(p) => p.material.as_slice(),
        // Widget materials (M21 21.59: `CanvasItem.material`).
        IxComponent::Ui(u) => u.material.as_slice(),
        IxComponent::MaterialOverlay { material } => std::slice::from_ref(material),
        // Sky and fog materials (M21 21.17).
        IxComponent::FogVolume(v) => v.material.as_slice(),
        IxComponent::Environment(e) => e.sky.as_ref().map_or(&[][..], |s| s.material.as_slice()),
        _ => &[],
    });
    let emitters = scenes
        .iter()
        .flat_map(|s| &s.nodes)
        .flat_map(|n| &n.components)
        .flat_map(|c| match c {
            IxComponent::ParticleSystem(s) => s.emitters.as_slice(),
            _ => &[],
        })
        // Systems saved as resources, reached only by path (M21 21.73: `preload`ed effects).
        .chain(effects.iter().flat_map(|e| &e.system.emitters))
        .flat_map(|p| p.material.as_slice());
    let particles: BTreeSet<&str> = components()
        .filter_map(|c| match c {
            IxComponent::Particles(p) => p.material.as_ref(),
            _ => None,
        })
        .chain(emitters.clone())
        .map(|m| m.as_str())
        .collect();
    for id in used.chain(emitters) {
        out.add(id.as_str(), ctx);
    }
    // Materials scripts export (M21 21.42: `@export var m: ShaderMaterial`).
    for id in exported_resources(scenes) {
        out.add(id.as_str(), ctx);
    }
    for path in ctx.resources.keys() {
        out.add(file_id(path).as_str(), ctx);
    }
    super::material::fade_drawn_by_particles(&mut out.entries, &meshes, &particles);
    out
}

/// The resources scripts' exported values name (singly or in arrays).
fn exported_resources(scenes: &[IxScene]) -> Vec<concordia_interchange::IxId> {
    let one = |v: &serde_json::Value| IxScriptRef::asset_ref(v).map(|r| r.id);
    scenes
        .iter()
        .flat_map(|s| &s.nodes)
        .flat_map(|n| &n.components)
        .filter_map(|c| match c {
            IxComponent::Script(s) => Some(s),
            _ => None,
        })
        .flat_map(|s| s.field_values.values())
        .flat_map(|v| match v {
            serde_json::Value::Array(items) => items.iter().filter_map(one).collect(),
            v => one(v).into_iter().collect::<Vec<_>>(),
        })
        .collect()
}

/// Adds what isn't per-scene: project settings, materials and the inventory.
fn add_parts(
    doc: &mut IxDocument,
    parts: ProjectParts,
    materials: Materials,
    inventory: Vec<concordia_interchange::IxInventoryItem>,
) {
    doc.input = parts.input;
    doc.ui = parts.ui;
    let mut scripts = parts.scripts;
    scripts.append(&mut doc.scripts);
    scripts.sort_by(|a, b| a.unit_id.cmp(&b.unit_id));
    scripts.dedup_by(|later, first| {
        let same = later.unit_id == first.unit_id;
        if same && first.singleton.is_none() {
            first.singleton = later.singleton.take();
        }
        same
    });
    doc.scripts = scripts;
    doc.physics.layer_names = parts.layer_names;
    doc.physics.fixed_timestep = parts.fixed_timestep;
    doc.assets.extend(materials.assets);
    doc.assets.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    doc.assets.dedup_by(|a, b| a.id == b.id);
    doc.materials = materials.materials.into_values().collect();
    doc.textures = materials.textures.into_values().collect();
    doc.baked_textures.extend(materials.baked.into_values());
    for e in parts.entries.into_iter().chain(materials.entries) {
        doc.report.push(e);
    }
    doc.report.finish();
    doc.inventory = inventory;
}

/// Gives every model asset its `.import` settings (LODs, UV1, the clips' bake rate).
fn apply_model_settings(doc: &mut IxDocument, models: &BTreeMap<ResPath, ModelSettings>) {
    for a in &mut doc.assets {
        let settings = ResPath::from_relative(&a.path)
            .ok()
            .and_then(|p| models.get(&p));
        if let Some(s) = settings {
            a.generate_lods = s.generate_lods;
            a.generate_uv1 = s.generate_uv1.then_some(true);
            a.sample_rate = s.animated.then_some(s.bake_fps);
        }
    }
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
    entries: Vec<ReportEntry>,
) -> IxDocument {
    let mut assets: BTreeMap<String, _> = BTreeMap::new();
    for a in extras.assets {
        assets.entry(a.id.to_string()).or_insert(a);
    }
    let mut scripts = extras.scripts;
    scripts.sort_by(|a, b| a.unit_id.cmp(&b.unit_id));
    scripts.dedup_by(|a, b| a.unit_id == b.unit_id);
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
        meshes: unique(extras.meshes, |m| m.id.to_string()),
        skeletons: unique(extras.skeletons, |s| s.id.to_string()),
        animations: unique(extras.animations, |a| a.id.to_string()),
        anim_controllers: Vec::new(),
        anim_graphs: unique(extras.anim_graphs, |g| g.id.to_string()),
        rigs: unique(extras.rigs, |r| r.id.to_string()),
        prefabs: Vec::new(),
        scenes,
        physics: IxPhysicsSettings::default(),
        scripts,
        traces: Vec::new(),
        input: Vec::new(),
        ui: None,
        inventory: Vec::new(),
        audio_buses: Vec::new(),
        ui_themes: Vec::new(),
        data: Vec::new(),
        effects: extras.effects,
        baked_textures: Vec::new(),
        report,
    }
}

/// Items several nodes may emit, once each by id (the first wins), in id order.
fn unique<T>(items: Vec<T>, id: impl Fn(&T) -> String) -> Vec<T> {
    let mut by_id: BTreeMap<String, T> = BTreeMap::new();
    for item in items {
        by_id.entry(id(&item)).or_insert(item);
    }
    by_id.into_values().collect()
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
