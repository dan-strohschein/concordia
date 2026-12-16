//! Assets named only by path (M21 21.42), imported the way Unreal's cook follows hard and soft
//! references from primary assets and cooks its additional directories: files the data
//! resources link to, files a script names in a `"res://…"` literal, every file in a folder a
//! script lists or builds paths in at run time, and every file in an `[import.godot]
//! always_import` folder, and (M21 21.58) mesh resources a script names. Each is imported (and so registered under its source path) and
//! reported as Info naming what referenced it; one the engine can't import is Dropped.

use std::collections::BTreeMap;

use concordia_assets::{ImageImporter, Importer};
use concordia_audio::SoundImporter;
use concordia_interchange::{
    IxAssetKind, IxDataValue, IxDocument, ReportCategory, ReportEntry, Severity, SourceRef,
};
use concordia_ui::FontImporter;

use super::res::Res;
use super::script_refs::{names, project_literals};
use crate::map::mappers::{PRIMITIVES, data_mesh};
use crate::map::project_mapper::{ProjectMapper, ProjectView};
use crate::map::scene::{SceneExtras, entry};
use crate::map::value::{file_asset, file_id};
use crate::map::view::{MapContext, MappedNode};
use crate::res_path::ResPath;
use crate::uid::project_files;

/// Image and font formats Godot imports that the engine doesn't.
const UNSUPPORTED: &[&str] = &[
    "webp", "svg", "bmp", "tga", "exr", "ktx", "dds", "woff", "woff2", "fnt",
];

/// Imports what data resources and scripts name by path, and the always-imported folders.
pub(crate) struct ReferencedAssets;

/// Why a file is imported.
#[derive(Debug, Clone)]
enum Reason {
    /// A data resource links to it.
    Data(String),
    /// A script names it.
    Script(ResPath),
    /// A script lists the folder or builds paths in it.
    ScriptFolder(ResPath, String),
    /// An `always_import` folder holds it.
    Setting(ResPath),
}

impl Reason {
    /// The referencing file (or setting).
    fn referrer(&self) -> String {
        match self {
            Self::Data(id) => id.clone(),
            Self::Script(s) | Self::ScriptFolder(s, _) => file_id(s).to_string(),
            Self::Setting(_) => "concordia.toml".to_owned(),
        }
    }

    fn why(&self) -> String {
        match self {
            Self::Data(id) => format!("the data resource {id} links to it"),
            Self::Script(s) => format!("the script {s} names it"),
            Self::ScriptFolder(s, folder) => {
                format!("the script {s} lists or builds paths in res://{folder}")
            }
            Self::Setting(folder) => format!("[import.godot] always_import names {folder}"),
        }
    }
}

impl ProjectMapper for ReferencedAssets {
    fn name(&self) -> &'static str {
        "referenced_assets"
    }

    fn map(&self, project: &ProjectView<'_>, doc: &mut IxDocument) {
        let root = project.root;
        let files: Vec<ResPath> = project_files(root)
            .files
            .iter()
            .filter_map(|f| ResPath::from_fs(root, f))
            .collect();
        let wanted = wanted(project, doc, &files);
        for (path, reason) in wanted {
            let rel = path.relative();
            if doc.assets.iter().any(|a| a.path == rel) {
                continue;
            }
            match importable_kind(&path, project.ctx.models) {
                Some(kind) => {
                    doc.assets.push(file_asset(&path, kind));
                    doc.report.push(imported(&path, &reason));
                }
                None if is_shader(rel) && has_material(doc, &path) => {
                    doc.report.push(imported(&path, &reason));
                }
                None if is_unsupported(rel) => doc.report.push(unsupported(&path, &reason)),
                None => {}
            }
        }
        doc.assets.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    }
}

/// Every project file something names by path, with the first reason found.
fn wanted(
    project: &ProjectView<'_>,
    doc: &IxDocument,
    files: &[ResPath],
) -> BTreeMap<ResPath, Reason> {
    let mut out = BTreeMap::new();
    let by_rel: BTreeMap<&str, &ResPath> = files.iter().map(|f| (f.relative(), f)).collect();
    for d in &doc.data {
        let mut linked = Vec::new();
        file_values(d.fields.values(), &mut linked);
        for rel in linked {
            if let Some(f) = by_rel.get(rel) {
                out.entry((*f).clone())
                    .or_insert_with(|| Reason::Data(d.id.to_string()));
            }
        }
    }
    for (script, literals) in project_literals(project.root, files) {
        for lit in literals {
            if let Some(f) = by_rel.get(lit.path.as_str()) {
                out.entry((*f).clone())
                    .or_insert_with(|| Reason::Script(script.clone()));
            } else if lit.dynamic {
                for f in files.iter().filter(|f| names(&lit.path, f.relative())) {
                    out.entry(f.clone())
                        .or_insert_with(|| Reason::ScriptFolder(script.clone(), lit.path.clone()));
                }
            }
        }
    }
    for folder in &project.import.always_import {
        for f in files
            .iter()
            .filter(|f| names(folder.relative(), f.relative()))
        {
            out.entry(f.clone())
                .or_insert_with(|| Reason::Setting(folder.clone()));
        }
    }
    out
}

/// The `.gdshader` files among `files` that a script names in a `"res://…"` literal (M21 21.45:
/// `preload`/`load` for a `ShaderMaterial` built at run time), each translated to a material
/// under its own path, as a soft reference cooks its asset.
pub(crate) fn script_shaders(root: &std::path::Path, files: &[ResPath]) -> Vec<ResPath> {
    let by_rel: BTreeMap<&str, &ResPath> = files.iter().map(|f| (f.relative(), f)).collect();
    let mut out: Vec<ResPath> = project_literals(root, files)
        .into_iter()
        .flat_map(|(_, literals)| literals)
        .filter(|lit| !lit.dynamic && is_shader(&lit.path))
        .filter_map(|lit| by_rel.get(lit.path.as_str()).map(|f| (*f).clone()))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Meshes saved as resources (`.tres`, binary `.res`) that a script names in a `"res://…"`
/// literal (M21 21.58: `preload("res://…/pile.res")` for a mesh a script spawns), each mapped as
/// a data mesh under its own path so `asset_ref` finds it, as a soft reference cooks its asset.
/// The surfaces' own materials aren't carried (the node a script makes picks its material).
pub(crate) fn script_meshes(ctx: &MapContext<'_>, files: &[ResPath], extras: &mut SceneExtras) {
    let by_rel: BTreeMap<&str, &ResPath> = files.iter().map(|f| (f.relative(), f)).collect();
    let mut named: BTreeMap<ResPath, ResPath> = BTreeMap::new();
    for (script, literals) in project_literals(ctx.root, files) {
        for lit in literals.into_iter().filter(|l| !l.dynamic) {
            if let Some(f) = by_rel.get(lit.path.as_str())
                && ctx.resources.contains_key(*f)
            {
                named.entry((*f).clone()).or_insert_with(|| script.clone());
            }
        }
    }
    for (path, script) in named {
        let Some(res) = Res::of_file(ctx, &path) else {
            continue;
        };
        let is_mesh = res.type_name == "ArrayMesh" || PRIMITIVES.contains(&res.type_name);
        if !is_mesh || extras.meshes.iter().any(|m| m.id == res.id()) {
            continue;
        }
        let mut out = MappedNode::default();
        let mapped = data_mesh(&res, &mut out).is_some();
        let reason = Reason::Script(script);
        for note in out.notes {
            let at = SourceRef {
                file: path.to_string(),
                object: String::new(),
                property_path: note.property,
            };
            let e = entry(
                note.severity,
                note.category,
                at,
                &note.feature,
                note.message,
            );
            extras.entries.push(e);
        }
        extras.meshes.append(&mut out.meshes);
        if mapped {
            extras.entries.push(imported(&path, &reason));
        }
    }
}

/// Whether the shader at `path` was translated to a material of its own ([`script_shaders`]).
fn has_material(doc: &IxDocument, path: &ResPath) -> bool {
    let id = file_id(path);
    doc.materials.iter().any(|m| m.id == id)
}

/// Whether project path `rel` is a Godot shader file.
fn is_shader(rel: &str) -> bool {
    extension(rel).as_deref() == Some("gdshader")
}

/// The project-relative files `values` link to, nested values included.
fn file_values<'d>(values: impl Iterator<Item = &'d IxDataValue>, out: &mut Vec<&'d str>) {
    for v in values {
        match v {
            IxDataValue::File(rel) => out.push(rel),
            IxDataValue::List(items) => file_values(items.iter(), out),
            IxDataValue::Map(entries) => file_values(entries.values(), out),
            IxDataValue::Object { fields, .. } => file_values(fields.values(), out),
            _ => {}
        }
    }
}

/// The asset kind the engine imports `path` as, by its importers' extensions (models: the ones
/// the format's outline readers read).
pub(crate) fn importable_kind(
    path: &ResPath,
    models: &std::collections::BTreeSet<ResPath>,
) -> Option<IxAssetKind> {
    let ext = extension(path.relative())?;
    let has = |exts: &[&str]| exts.contains(&ext.as_str());
    if has(ImageImporter.extensions()) {
        Some(IxAssetKind::Image)
    } else if has(FontImporter.extensions()) {
        Some(IxAssetKind::Font)
    } else if has(SoundImporter.extensions()) {
        Some(IxAssetKind::Audio)
    } else {
        models.contains(path).then_some(IxAssetKind::Model)
    }
}

fn is_unsupported(rel: &str) -> bool {
    extension(rel).is_some_and(|e| UNSUPPORTED.contains(&e.as_str()))
}

fn extension(rel: &str) -> Option<String> {
    let name = rel.rsplit('/').next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| ext.to_ascii_lowercase())
}

fn at(path: &ResPath, reason: &Reason) -> SourceRef {
    SourceRef {
        file: reason.referrer(),
        object: file_id(path).to_string(),
        property_path: String::new(),
    }
}

fn imported(path: &ResPath, reason: &Reason) -> ReportEntry {
    ReportEntry::new(
        Severity::Info,
        ReportCategory::Asset,
        at(path, reason),
        "referenced_asset",
        format!(
            "{path} is imported because {}; scripts resolve it by path (asset_ref)",
            reason.why()
        ),
    )
}

fn unsupported(path: &ResPath, reason: &Reason) -> ReportEntry {
    ReportEntry::new(
        Severity::Dropped,
        ReportCategory::Asset,
        at(path, reason),
        "referenced_asset",
        format!(
            "{} but the engine imports PNG, JPEG and HDR images and TTF and OTF fonts; convert \
             {path} to import it",
            reason.why()
        ),
    )
}
