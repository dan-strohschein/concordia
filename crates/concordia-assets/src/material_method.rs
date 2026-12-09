//! `material.get` and `material.set`: read and write `.material.ron` files as canonical text
//! (M2 phase 2.3c, ADR-0068). File writes are attributed in `log.tail`, never journaled (D9).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_command::Actor;
use concordia_core::id::AssetId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::json;

use concordia_material_graph::ShaderError;

use crate::material::{
    Material, MaterialError, MaterialFormat, MaterialNode, SLAB_TARGETS, read_material_with_format,
    write_material,
};
use crate::module::{api_error, db, publish_asset};

/// Read a `.material.ron` file as a layered material (M1's flat files read as one slab, `migrated: true`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MaterialGet;

/// `material.get` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct MaterialGetParams {
    /// Project-relative path, e.g. "assets/materials/steel.material.ron".
    pub path: String,
}

/// `material.get` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MaterialGetResult {
    /// The material.
    pub material: Material,
    /// True if the file is M1's flat format (saving rewrites it as layered text).
    pub migrated: bool,
    /// The asset id, if the file has been imported.
    pub id: Option<AssetId>,
}

impl Method for MaterialGet {
    const NAME: &'static str = "material.get";
    const MUTATES: bool = false;
    type Params = MaterialGetParams;
    type Result = MaterialGetResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: MaterialGetParams,
    ) -> Result<MaterialGetResult, ApiError> {
        let rel = material_path(&p.path)?;
        let abs = engine.project().join(&rel);
        let text = std::fs::read_to_string(&abs).map_err(|e| {
            ApiError::new(
                ApiErrorKind::InvalidParams,
                format!("cannot read material {}: {e}", p.path),
            )
        })?;
        let (mut material, format) = read_material_with_format(&text)
            .map_err(|e| ApiError::new(ApiErrorKind::SceneParse, format!("{}: {e}", p.path)))?;
        reflect_slang(engine.project(), &rel, &mut material);
        Ok(MaterialGetResult {
            material,
            migrated: format == MaterialFormat::M1,
            id: db(engine)?.id_at(&rel),
        })
    }
}

/// Write a material to a `.material.ron` file (created if missing) as canonical text and import it, so the renderer redraws it. Invalid materials are refused with the node and field. Attributed in log.tail; not undoable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MaterialSet;

/// `material.set` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct MaterialSetParams {
    /// Project-relative path ending in ".material.ron".
    pub path: String,
    /// The whole material (read it with material.get, change it, send it back).
    pub material: Material,
    /// Who is writing (attribution in the log).
    pub actor: Option<Actor>,
}

/// `material.set` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MaterialSetResult {
    /// Asset id (refer to it as "asset:<id>").
    pub id: AssetId,
    /// False if the file already held this text.
    pub written: bool,
}

impl Method for MaterialSet {
    const NAME: &'static str = "material.set";
    const MUTATES: bool = false;
    type Params = MaterialSetParams;
    type Result = MaterialSetResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: MaterialSetParams,
    ) -> Result<MaterialSetResult, ApiError> {
        let rel = material_path(&p.path)?;
        let text = write_material(&p.material).map_err(|e| refused(&e, &p.material))?;
        let abs = engine.project().join(&rel);
        let written = std::fs::read_to_string(&abs).ok().as_deref() != Some(text.as_str());
        if written {
            write_file(&abs, &text)?;
        }
        let id = db(engine)?.import(&rel).map_err(api_error)?.id;
        let actor = ctx
            .actor
            .as_ref()
            .map_or_else(|| "none".into(), Actor::to_string);
        tracing::info!(target: "concordia::assets", actor, path = %p.path, id = %id, written, "material saved");
        publish_asset(engine, &p.path, id, &actor);
        Ok(MaterialSetResult { id, written })
    }
}

/// Save a material as one undoable edit by the actor (⌘Z restores the file; the material editor's save). Invalid materials are refused with the node and field. Without an open scene there is no history to undo in, and it saves like material.set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MaterialEdit;

/// `material.edit` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct MaterialEditParams {
    /// Project-relative path ending in ".material.ron".
    pub path: String,
    /// The whole material.
    pub material: Material,
    /// Who is editing (the undo step and the log name them).
    pub actor: Option<Actor>,
}

impl Method for MaterialEdit {
    const NAME: &'static str = "material.edit";
    const MUTATES: bool = true;
    type Params = MaterialEditParams;
    type Result = MaterialSetResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: MaterialEditParams,
    ) -> Result<MaterialSetResult, ApiError> {
        if engine.scene_path().is_none() {
            let set = MaterialSetParams {
                path: p.path,
                material: p.material,
                actor: p.actor,
            };
            return MaterialSet::call(engine, ctx, set);
        }
        let rel = material_path(&p.path)?;
        let text = write_material(&p.material).map_err(|e| refused(&e, &p.material))?;
        let label = format!("Edit {}", p.path);
        let written = engine.write_text(ctx, &label, &p.path, ".material.ron", &text)?;
        // The commit re-imported it (documents_changed); this finds the id, importing if it is new.
        let id = match db(engine)?.id_at(&rel) {
            Some(id) => id,
            None => db(engine)?.import(&rel).map_err(api_error)?.id,
        };
        Ok(MaterialSetResult { id, written })
    }
}

/// A project-relative `.material.ron` path.
fn material_path(path: &str) -> Result<PathBuf, ApiError> {
    if !path.ends_with(".material.ron") {
        return Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            format!("{path:?} is not a .material.ron file"),
        ));
    }
    crate::db::relative(Path::new(path)).map_err(api_error)
}

fn write_file(abs: &Path, text: &str) -> Result<(), ApiError> {
    let io =
        |e: std::io::Error| ApiError::new(ApiErrorKind::SceneIo, format!("{}: {e}", abs.display()));
    if let Some(dir) = abs.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    std::fs::write(abs, text).map_err(io)
}

/// Reads a Slang material's file into its `module` (its reflected parameters, for the Details
/// panel); a file that can't be read or parsed leaves it absent (the import reports why).
fn reflect_slang(project: &Path, rel: &Path, material: &mut Material) {
    let Some(slang) = material.slang.as_mut() else {
        return;
    };
    let Ok(path) = crate::db::companion_path(rel, &slang.file) else {
        return;
    };
    slang.module = std::fs::read_to_string(project.join(&path))
        .ok()
        .and_then(|code| crate::material_slang::read_slang_module(&path, &code).ok());
}

/// An invalid material, with the node, the `node.field` and a pointer into the params.
fn refused(e: &MaterialError, material: &Material) -> ApiError {
    let mut err = ApiError::new(ApiErrorKind::InvalidParams, format!("material: {e}"))
        .see("concordia://schema/method/material.set");
    if let MaterialError::Shader { first, .. } = e {
        return shader_refused(err, first);
    }
    if let Some(field) = e.field() {
        err = err.with("field", json!(field));
        if field == "slang" {
            err = err.at("/material/slang");
        }
    }
    if let Some(node) = e.node() {
        err = err.with("node", json!(node));
        if let Some(pointer) = pointer(material, node, e.field()) {
            err = err.at(pointer);
        }
    }
    err
}

/// A shader graph refusal: `shader_node` (and `pin`) or `drive`, and its pointer.
fn shader_refused(mut err: ApiError, e: &ShaderError) -> ApiError {
    err = err.see("concordia://schema/method/material.list_nodes");
    if let Some(node) = &e.node {
        err = err.with("shader_node", json!(node));
        let mut at = format!("/material/shader/nodes/{node}");
        if let Some(pin) = &e.pin {
            err = err.with("pin", json!(pin));
            at.push_str(&format!("/inputs/{pin}"));
        }
        err = err.at(at);
    } else if let Some(drive) = &e.drive {
        err = err
            .with("drive", json!(drive))
            .at(format!("/material/shader/drives/{drive}"));
    }
    err
}

/// List the nodes a material's shader graph can use (ADR-0386): inputs, constants, parameters, maths, vectors, colour, noise, patterns, textures, normals, UVs and view effects, with typed pins and docs. Unconnected inputs fall back to their defaults (a `uv` input reads the first UV set, a `position` the world position); a single number connects to any vector input. Drive a material input by adding `"<node>.<field>": Link(<shader node>, <output>)` to `shader.drives`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MaterialListNodes;

/// `material.list_nodes` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct MaterialListNodesParams {}

/// `material.list_nodes` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MaterialListNodesResult {
    /// Nodes by op, in `graph.list_nodes`'s shape.
    pub nodes: serde_json::Value,
    /// What a layer (`Slab`) can have driven, with each field's width; a blend drives `mix`, a coverage `coverage`.
    pub slab_targets: BTreeMap<String, u8>,
}

impl Method for MaterialListNodes {
    const NAME: &'static str = "material.list_nodes";
    const MUTATES: bool = false;
    type Params = MaterialListNodesParams;
    type Result = MaterialListNodesResult;

    fn call(
        _: &mut Engine,
        _: &CallCtx,
        _: MaterialListNodesParams,
    ) -> Result<MaterialListNodesResult, ApiError> {
        Ok(MaterialListNodesResult {
            nodes: concordia_material_graph::material_library().to_json(),
            slab_targets: SLAB_TARGETS
                .iter()
                .map(|(f, w)| ((*f).to_owned(), *w))
                .collect(),
        })
    }
}

/// `/material/nodes/<node>/<Variant>[/<field path>]` for `node.field[i]`.
fn pointer(material: &Material, node: &str, field: Option<&str>) -> Option<String> {
    let variant = match material.node(node)? {
        MaterialNode::Slab(_) => "Slab",
        MaterialNode::Vertical { .. } => "Vertical",
        MaterialNode::Horizontal { .. } => "Horizontal",
        MaterialNode::Coverage { .. } => "Coverage",
    };
    let mut out = format!("/material/nodes/{node}/{variant}");
    if let Some(rest) = field.and_then(|f| f.split_once('.')).map(|(_, r)| r) {
        let path = rest.replace(['.', '['], "/").replace(']', "");
        out.push('/');
        out.push_str(&path);
    }
    Some(out)
}
