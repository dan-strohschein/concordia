//! `asset.transient_create`, `asset.transient_update`, `asset.transient_release` and
//! `asset.transient_list`: the play world's run-time assets over the Engine API (M21 21.8). Every
//! change is a `TransientOp` applied through the play session's command log with the caller's
//! actor; scripts (21.9) reach the same `TransientSession::apply`.

use std::collections::BTreeMap;

use base64::Engine as _;
use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method, MethodInfo};
use concordia_command::Actor;
use concordia_core::transient::TransientId;
use concordia_reflect::Reflect;
use concordia_terra::{SimClock, World};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::mesh::MeshRange;
use super::texture::TextureRegion;
use super::{
    MaterialInstance, TransientAsset, TransientError, TransientInfo, TransientOp, TransientRef,
    TransientSession, TransientUpdate,
};
use crate::builtin::Builtin;
use crate::data::{MeshData, TextureData, TextureFormat};
use crate::db::AssetDb;
use crate::source::AssetSource;

/// Mesh streams over the API: missing normals are computed from the triangles, missing tangents
/// by MikkTSpace and missing UVs default to zero.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct MeshStreams {
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals (empty: computed).
    #[serde(default)]
    pub normals: Vec<[f32; 3]>,
    /// Tangents with bitangent sign (empty: MikkTSpace from the UVs).
    #[serde(default)]
    pub tangents: Vec<[f32; 4]>,
    /// First UV set (empty: zero).
    #[serde(default)]
    pub uv0: Vec<[f32; 2]>,
    /// Second UV set (optional).
    #[serde(default)]
    pub uv1: Vec<[f32; 2]>,
    /// Vertex colors (optional).
    #[serde(default)]
    pub colors: Vec<[f32; 4]>,
    /// Triangle-list indices.
    pub indices: Vec<u32>,
    /// Custom vertex data, four floats a vertex (optional; M21 21.50, Godot's `ARRAY_CUSTOM0`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom0: Vec<[f32; 4]>,
    /// Custom streams 1–3 (optional; M21 21.56, `ARRAY_CUSTOM1`–`3`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom1: Vec<[f32; 4]>,
    /// The third custom stream (optional).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom2: Vec<[f32; 4]>,
    /// The fourth custom stream (optional).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom3: Vec<[f32; 4]>,
}

impl MeshStreams {
    /// The mesh, with missing normals, tangents and UVs filled in.
    pub fn into_mesh(self) -> MeshData {
        let n = self.positions.len();
        let normals = match self.normals.is_empty() {
            true => crate::embedding::vertex_normals(&self.positions, &self.indices),
            false => self.normals,
        };
        let mut mesh = MeshData {
            uv0: filled(self.uv0, [0.0; 2], n),
            uv1: self.uv1,
            colors: self.colors,
            custom0: self.custom0,
            custom1: self.custom1,
            custom2: self.custom2,
            custom3: self.custom3,
            normals,
            positions: self.positions,
            indices: self.indices,
            ..MeshData::default()
        };
        match self.tangents.is_empty() {
            true => mikktspace_or_perpendicular(&mut mesh),
            false => mesh.tangents = self.tangents,
        }
        mesh
    }
}

/// `stream`, or `n` copies of `fill` when it is empty.
/// MikkTSpace tangents; a mesh MikkTSpace can't take (bad indices, caught later by the checks)
/// keeps the perpendicular tangents `generate_tangents` starts from.
fn mikktspace_or_perpendicular(mesh: &mut MeshData) {
    if let Err(e) = crate::generate_tangents(mesh) {
        tracing::debug!("transient mesh tangents: {e}");
    }
}

fn filled<T: Clone>(stream: Vec<T>, fill: T, n: usize) -> Vec<T> {
    match stream.is_empty() {
        true => vec![fill; n],
        false => stream,
    }
}

/// A single-mip texture over the API: tightly packed rows from the top, base64.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TextureBytes {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Texel format.
    pub format: TextureFormat,
    /// The texels, standard base64.
    pub data_base64: String,
}

impl TextureBytes {
    /// The texture (its bytes decoded).
    pub fn into_texture(self) -> Result<TextureData, TransientError> {
        Ok(TextureData {
            width: self.width,
            height: self.height,
            format: self.format,
            mips: vec![decode(&self.data_base64)?],
        })
    }
}

/// A rectangle of new texels over the API (base64).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RegionBytes {
    /// Left column.
    pub x: u32,
    /// Top row.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// The texels, rows from the top, standard base64.
    pub data_base64: String,
}

fn decode(text: &str) -> Result<Vec<u8>, TransientError> {
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|e| TransientError::texture("data_base64", format!("not standard base64: {e}")))
}

/// What `asset.transient_create` makes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TransientAssetDesc {
    /// A mesh.
    Mesh(MeshStreams),
    /// A material instance: a parent material and parameter overrides.
    Material(MaterialInstance),
    /// A texture.
    Texture(TextureBytes),
}

/// What `asset.transient_update` changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TransientUpdateDesc {
    /// Replace a mesh whole.
    Mesh(MeshStreams),
    /// Replace part of a mesh's streams and indices.
    MeshRange(MeshRange),
    /// Merge parameter overrides into a material instance (`null` removes one).
    Material {
        /// Overrides by `<node>.<field>` or material field.
        parameters: BTreeMap<String, Value>,
    },
    /// Replace a texture whole.
    Texture(TextureBytes),
    /// Write a region of a single-mip texture.
    TextureRegion(RegionBytes),
}

/// Make a mesh, a material instance or a texture in the play world (created paused if needed); it lives until released or play stops, is never saved, and returns a transient:<kind>/<n> reference components in the play world can use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetTransientCreate;

/// `asset.transient_create` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetTransientCreateParams {
    /// What to make.
    pub asset: TransientAssetDesc,
    /// Who is asking.
    pub actor: Option<Actor>,
}

/// `asset.transient_create` / `asset.transient_update` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TransientResult {
    /// The asset's reference.
    pub reference: TransientRef,
    /// Its generation now (moves on every change).
    pub generation: u64,
}

/// Change a transient asset: replace a mesh or texture whole, update a mesh's vertex/index sub-range or a texture region, or merge material parameter overrides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetTransientUpdate;

/// `asset.transient_update` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetTransientUpdateParams {
    /// The asset (transient:<kind>/<n>).
    pub reference: TransientRef,
    /// The change.
    pub update: TransientUpdateDesc,
    /// Who is asking.
    pub actor: Option<Actor>,
}

/// Release a transient asset (its GPU copy is freed after the frames using it); stop referencing it first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetTransientRelease;

/// `asset.transient_release` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetTransientReleaseParams {
    /// The asset (transient:<kind>/<n>).
    pub reference: TransientRef,
    /// Who is asking.
    pub actor: Option<Actor>,
}

/// `asset.transient_release` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TransientReleased {
    /// The released asset.
    pub reference: TransientRef,
}

/// List the play world's live transient assets (empty when not playing) and the last stopped session's leaks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetTransientList;

/// `asset.transient_list` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetTransientListParams {}

/// `asset.transient_list` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetTransientListResult {
    /// Whether there is a play world.
    pub playing: bool,
    /// Its live transient assets, by reference.
    pub assets: Vec<TransientInfo>,
    /// Transient commands applied this session.
    pub applied: u64,
    /// What the last stopped session never released (its leak report).
    pub leaked: Vec<TransientInfo>,
}

impl Method for AssetTransientCreate {
    const NAME: &'static str = "asset.transient_create";
    const MUTATES: bool = true;
    type Params = AssetTransientCreateParams;
    type Result = TransientResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: AssetTransientCreateParams,
    ) -> Result<TransientResult, ApiError> {
        let asset = match p.asset {
            TransientAssetDesc::Mesh(streams) => TransientAsset::Mesh(streams.into_mesh()),
            TransientAssetDesc::Material(instance) => TransientAsset::Material(instance),
            TransientAssetDesc::Texture(bytes) => {
                TransientAsset::Texture(bytes.into_texture().map_err(api_error)?)
            }
        };
        let (id, generation) = apply(engine, ctx, TransientOp::Create(asset))?;
        Ok(TransientResult {
            reference: id.into(),
            generation,
        })
    }
}

impl Method for AssetTransientUpdate {
    const NAME: &'static str = "asset.transient_update";
    const MUTATES: bool = true;
    type Params = AssetTransientUpdateParams;
    type Result = TransientResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: AssetTransientUpdateParams,
    ) -> Result<TransientResult, ApiError> {
        let id = p.reference.0;
        let update = update_of(p.update).map_err(api_error)?;
        let (id, generation) = apply(engine, ctx, TransientOp::Update { id, update })?;
        Ok(TransientResult {
            reference: id.into(),
            generation,
        })
    }
}

impl Method for AssetTransientRelease {
    const NAME: &'static str = "asset.transient_release";
    const MUTATES: bool = true;
    type Params = AssetTransientReleaseParams;
    type Result = TransientReleased;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: AssetTransientReleaseParams,
    ) -> Result<TransientReleased, ApiError> {
        let id = p.reference.0;
        let (id, _) = apply(engine, ctx, TransientOp::Release { id })?;
        Ok(TransientReleased {
            reference: id.into(),
        })
    }
}

impl Method for AssetTransientList {
    const NAME: &'static str = "asset.transient_list";
    const MUTATES: bool = false;
    const PURE: bool = true;
    type Params = AssetTransientListParams;
    type Result = AssetTransientListResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: AssetTransientListParams,
    ) -> Result<AssetTransientListResult, ApiError> {
        let session = engine
            .world(concordia_api::WorldSel::play)
            .ok()
            .and_then(|w| w.resource::<TransientSession>());
        Ok(AssetTransientListResult {
            playing: session.is_some(),
            assets: session.map(|s| s.assets.list()).unwrap_or_default(),
            applied: session.map_or(0, |s| s.log.applied()),
            leaked: engine
                .state::<super::LastLeaks>()
                .map(|l| l.0.clone())
                .unwrap_or_default(),
        })
    }
}

/// The API's transient methods.
pub(crate) fn methods() -> Vec<MethodInfo> {
    vec![
        MethodInfo::of::<AssetTransientCreate>(),
        MethodInfo::of::<AssetTransientUpdate>(),
        MethodInfo::of::<AssetTransientRelease>(),
        MethodInfo::of::<AssetTransientList>(),
    ]
}

fn update_of(update: TransientUpdateDesc) -> Result<TransientUpdate, TransientError> {
    Ok(match update {
        TransientUpdateDesc::Mesh(streams) => TransientUpdate::Mesh(Box::new(streams.into_mesh())),
        TransientUpdateDesc::MeshRange(range) => TransientUpdate::MeshRange(range),
        TransientUpdateDesc::Material { parameters } => TransientUpdate::Material(parameters),
        TransientUpdateDesc::Texture(bytes) => TransientUpdate::Texture(bytes.into_texture()?),
        TransientUpdateDesc::TextureRegion(r) => TransientUpdate::TextureRegion(TextureRegion {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
            bytes: decode(&r.data_base64)?,
        }),
    })
}

/// Applies `op` to the play world's transient session as the caller; returns the asset's id
/// and generation (0 once released).
fn apply(
    engine: &mut Engine,
    ctx: &CallCtx,
    op: TransientOp,
) -> Result<(TransientId, u64), ApiError> {
    let actor = ctx.actor()?.clone();
    engine.play_world_mut()?;
    let (db, world) = engine.state_and_play_mut::<AssetDb>();
    let world = world.ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?;
    let tick = world.resource::<SimClock>().map_or(0, |c| c.tick.0);
    let session = world.resource_mut::<TransientSession>().ok_or_else(|| {
        ApiError::new(
            ApiErrorKind::Internal,
            "the play world has no transient session (the assets module did not start it)",
        )
    })?;
    let mut builtins = Builtin;
    let parents = parents(db, &mut builtins);
    let what = op_name(&op);
    let id = session
        .apply(op, &actor, tick, parents)
        .map_err(api_error)?;
    let generation = session.assets.generation(id).unwrap_or(0);
    crate::script_materials::publish_materials(world);
    tracing::info!(target: "concordia::assets", actor = %actor, reference = %id, generation, tick, "transient asset {what}");
    Ok((id, generation))
}

/// Applies the play world's queued script asset commands (M21 21.9), oldest first, reading
/// parent materials from the asset database; returns the refused ones. Called after the
/// simulation advances (`AssetsModule::after_sim`).
pub fn apply_queued_script_assets(engine: &mut Engine) -> Vec<super::ScriptAssetRefusal> {
    let (db, world) = engine.state_and_play_mut::<AssetDb>();
    let Some(world) = world else {
        return Vec::new();
    };
    let mut builtins = Builtin;
    super::apply_script_assets(world, parents(db, &mut builtins))
}

/// [`apply_queued_script_assets`] for a play world already taken from the engine (play stopping,
/// M21 21.111).
pub(crate) fn apply_script_assets_in(engine: &mut Engine, world: &mut World) {
    let mut builtins = Builtin;
    super::apply_script_assets(world, parents(engine.state_mut::<AssetDb>(), &mut builtins));
}

/// Where non-transient parents are read: the asset database, or the built-ins without one.
fn parents<'a>(db: Option<&'a mut AssetDb>, builtins: &'a mut Builtin) -> &'a mut dyn AssetSource {
    match db {
        Some(db) => db,
        None => builtins,
    }
}

fn op_name(op: &TransientOp) -> &'static str {
    match op {
        TransientOp::Create(_) | TransientOp::CreateNamed { .. } => "created",
        TransientOp::Update { .. } => "updated",
        TransientOp::Release { .. } => "released",
    }
}

/// Maps refusals to API errors agents can act on.
pub(crate) fn api_error(e: TransientError) -> ApiError {
    let message = e.to_string();
    match e {
        TransientError::Unknown(_) | TransientError::WrongKind { .. } => {
            ApiError::new(ApiErrorKind::InvalidParams, message)
                .at("/reference")
                .suggest(["asset.transient_list lists the live transient assets".to_owned()])
        }
        TransientError::NotTransient(_) | TransientError::BadName(..) => {
            ApiError::new(ApiErrorKind::InvalidParams, message)
        }
        TransientError::Mesh { field, .. }
        | TransientError::Texture { field, .. }
        | TransientError::Material { field, .. } => {
            ApiError::new(ApiErrorKind::ValueInvalid, message).with("field", json!(field))
        }
        TransientError::Effect(_) => ApiError::new(ApiErrorKind::ValueInvalid, message),
        TransientError::Exhausted => ApiError::new(ApiErrorKind::Internal, message),
    }
}
