//! `asset.unwrap`: an undoable request to generate an asset's UVs (M15 15.4c). It edits the
//! sidecar's UV settings with `Engine::write_text`, and the module's `documents_changed`
//! re-imports the asset after the edit, its undo and its redo alike.

use std::path::Path;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_command::Actor;
use concordia_core::id::AssetId;
use concordia_reflect::Reflect;
use concordia_scene::{read_document, write_document};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::module::{api_error, db, no_db};
use crate::{
    AssetDb, AssetError, AssetRef, MeshUvs, Sidecar, Uv1Mode, UvEdit, UvResolution, UvsMode,
};

/// The label of the sidecar edit in the transaction history.
const LABEL: &str = "asset.unwrap";

/// Generate UVs for a model: sets its sidecar's uvs, uv1 and uv_resolution (none given: uv1 "generate", a unique second set), re-imports it and returns asset.uv_stats. One undo step; needs an open scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetUnwrap;

/// `asset.unwrap` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetUnwrapParams {
    /// "asset:<id>" (or one of its meshes; the settings are the whole asset's).
    pub asset: String,
    /// uv0: "keep", "generate_if_missing" or "regenerate".
    pub uvs: Option<String>,
    /// uv1: "keep" or "generate".
    pub uv1: Option<String>,
    /// Atlas texels the padding is measured in (16..=16384).
    pub uv_resolution: Option<u32>,
    /// Who is unwrapping (required; logged).
    pub actor: Option<Actor>,
}

/// `asset.unwrap` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetUnwrapResult {
    /// False if the sidecar already held these settings.
    pub written: bool,
    /// asset.uv_stats after the re-import.
    pub meshes: Vec<MeshUvs>,
}

impl Method for AssetUnwrap {
    const NAME: &'static str = "asset.unwrap";
    const MUTATES: bool = true;
    type Params = AssetUnwrapParams;
    type Result = AssetUnwrapResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: AssetUnwrapParams,
    ) -> Result<AssetUnwrapResult, ApiError> {
        let asset: AssetRef = p
            .asset
            .parse()
            .map_err(|e: crate::AssetRefError| at(api_error(e.into()), "/asset"))?;
        let edit = edit(&p)?;
        let (id, path) = mesh_asset(db(engine)?, &asset)?;
        let mut sidecar = read_sidecar(engine, &path)?;
        edit.apply(&mut sidecar.settings)
            .map_err(|e| ApiError::new(ApiErrorKind::Internal, format!("{path}: {e}")))?;
        db(engine)?
            .import_with_settings(id, &sidecar.settings)
            .map_err(|e| refused_import(&asset, e))?;
        let text = write_document(&sidecar)
            .map_err(|e| ApiError::new(ApiErrorKind::Internal, format!("{path}: {e}")))?;
        let written = engine.write_text(ctx, LABEL, &path, Sidecar::SUFFIX, &text)?;
        tracing::info!(target: "concordia::assets", actor = %ctx.actor()?, asset = %asset, written, "asset unwrapped");
        let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
        let meshes = db
            .ok_or_else(no_db)?
            .uv_stats(&asset, registry)
            .map_err(api_error)?;
        Ok(AssetUnwrapResult { written, meshes })
    }
}

/// The settings change `p` asks for (none given: generate `uv1`), each field validated.
fn edit(p: &AssetUnwrapParams) -> Result<UvEdit, ApiError> {
    let mut edit = UvEdit {
        uvs: p
            .uvs
            .as_deref()
            .map(choice::<UvsMode>)
            .transpose()
            .map_err(|e| e.at("/uvs"))?,
        uv1: p
            .uv1
            .as_deref()
            .map(choice::<Uv1Mode>)
            .transpose()
            .map_err(|e| e.at("/uv1"))?,
        uv_resolution: p
            .uv_resolution
            .map(UvResolution::new)
            .transpose()
            .map_err(|e| invalid(e).at("/uv_resolution"))?,
    };
    if edit.uvs.is_none() && edit.uv1.is_none() {
        edit.uv1 = Some(Uv1Mode::Generate);
    }
    Ok(edit)
}

/// A mode from its sidecar spelling (the error names the field and the choices).
fn choice<T: serde::de::DeserializeOwned>(name: &str) -> Result<T, ApiError> {
    serde_json::from_value(Value::String(name.to_owned())).map_err(|e| invalid(e.to_string()))
}

/// The asset `asset` names and its sidecar's project-relative path; it must have meshes.
fn mesh_asset(db: &AssetDb, asset: &AssetRef) -> Result<(AssetId, String), ApiError> {
    let selection = db
        .mesh_selection(asset)
        .map_err(|e| at(api_error(e), "/asset"))?;
    if selection.all.is_empty() {
        return Err(invalid(format!("{asset} has no meshes to unwrap")).at("/asset"));
    }
    let source = db.path_of(selection.id).ok_or_else(|| {
        ApiError::new(
            ApiErrorKind::Internal,
            format!("{asset} has no source file"),
        )
    })?;
    let sidecar = Sidecar::path_for(source);
    Ok((selection.id, slashes(&sidecar)))
}

/// The sidecar at project-relative `path`, as written on disk.
fn read_sidecar(engine: &Engine, path: &str) -> Result<Sidecar, ApiError> {
    let text = engine
        .read_text(path, Sidecar::SUFFIX)?
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, format!("{path} is missing")))?;
    read_document(&text).map_err(|e| ApiError::new(ApiErrorKind::Internal, format!("{path}: {e}")))
}

/// Settings the asset doesn't import with are the caller's to change.
fn refused_import(asset: &AssetRef, e: AssetError) -> ApiError {
    match e {
        AssetError::Import { .. } => {
            invalid(format!("{asset} does not import with these settings: {e}"))
        }
        other => api_error(other),
    }
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message)
}

/// `e` pointing at `pointer` when it is the caller's mistake.
fn at(e: ApiError, pointer: &str) -> ApiError {
    match e.kind {
        ApiErrorKind::InvalidParams => e.at(pointer),
        _ => e,
    }
}

/// A relative path with `/` separators, as the Engine API's file methods take it.
fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
