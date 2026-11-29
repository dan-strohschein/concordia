//! `cloth.create`, `cloth.inspect`, `cloth.set_map` and `cloth.proxies`.

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use concordia_assets::{AssetDb, AssetRef, MeshData};
use concordia_core::ddc::Ddc;

use crate::{
    BodyProxies, ClothError, EXTENSION, Garment, Map, Maps, PROXIES_EXTENSION, SimSpec, Stored,
    TetherMode, derived, tethers,
};

/// Make a garment from a skinned mesh and write it as a .garment.ron (e.g. {"mesh": "asset:<id>#mesh/Cape", "path": "garments/cape.garment.ron", "triangles": 400}). Every vertex starts skinned (max distance 0); free the parts that should move with cloth.set_map. The simulation mesh is derived data in the DDC; the garment is one undoable edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothCreate;

/// `cloth.create` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClothCreateParams {
    /// The skinned render mesh ("asset:<id>#mesh/…").
    pub mesh: String,
    /// Project-relative output path ending in .garment.ron.
    pub path: String,
    /// Target triangles of the simulation mesh (at least 1; default 400).
    pub triangles: Option<u32>,
    /// The most simplifying may move the surface, relative to its extent (default 0.01).
    pub max_error: Option<f32>,
    /// How tethers measure (default Geodesic).
    pub tethers: Option<TetherMode>,
    /// Who is creating it (required; logged).
    pub actor: Option<Actor>,
}

/// `cloth.create` and `cloth.inspect` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothSummary {
    /// The garment file.
    pub path: String,
    /// Simulation vertices (per-vertex maps have this many values).
    pub vertices: u32,
    /// Simulation triangles.
    pub triangles: u32,
    /// Vertices with max distance 0 (skinned exactly).
    pub anchors: u32,
    /// Tethers (one per free vertex).
    pub tethers: u32,
    /// The derived data's DDC key.
    pub cache_key: String,
    /// It was read from the DDC rather than rebuilt.
    pub cached: bool,
}

/// Summarise a garment: its simulation mesh, anchors and tethers (rebuilding the derived data if the DDC lacks it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothInspect;

/// `cloth.inspect` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClothInspectParams {
    /// The .garment.ron file.
    pub path: String,
}

/// Set one of a garment's per-vertex maps (max_distance, backstop_distance, backstop_radius, stiffness, mass or damping) to a Uniform value or PerVertex values (one per simulation vertex; cloth.inspect gives the count). One undoable edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothSetMap;

/// `cloth.set_map` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClothSetMapParams {
    /// The .garment.ron file.
    pub path: String,
    /// The map's name.
    pub map: String,
    /// Its new values.
    pub value: Map,
    /// Who is editing (required; logged).
    pub actor: Option<Actor>,
}

/// Fit body proxies (spheres and tapered capsules on joints) to a skinned body and write them as a .proxies.ron, for garments to collide with (e.g. {"skin": "asset:<id>#skin/Body", "meshes": ["asset:<id>#mesh/Body"], "path": "garments/body.proxies.ron"}). The meshes are the body's parts on that skin; one undoable edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothProxies;

/// `cloth.proxies` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClothProxiesParams {
    /// The body's skin ("asset:<id>#skin/…").
    pub skin: String,
    /// The body's meshes on that skin ("asset:<id>#mesh/…"; at least one).
    pub meshes: Vec<String>,
    /// Project-relative output path ending in .proxies.ron.
    pub path: String,
    /// Who is writing it (required; logged).
    pub actor: Option<Actor>,
}

/// `cloth.proxies` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothProxiesResult {
    /// The proxies file.
    pub path: String,
    /// Proxies written (one per joint that holds vertices).
    pub proxies: u32,
}

impl Method for ClothProxies {
    const NAME: &'static str = "cloth.proxies";
    const MUTATES: bool = true;
    type Params = ClothProxiesParams;
    type Result = ClothProxiesResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ClothProxiesParams,
    ) -> Result<ClothProxiesResult, ApiError> {
        engine.project_file(&p.path, PROXIES_EXTENSION)?;
        if p.meshes.is_empty() {
            return Err(invalid("`meshes` needs at least one mesh").at("/meshes"));
        }
        let skin: AssetRef = p
            .skin
            .parse()
            .map_err(|e| invalid(format!("{}: {e}", p.skin)).at("/skin"))?;
        let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
        let db = db.ok_or_else(|| invalid("cloth needs [assets]"))?;
        let skeleton = concordia_anim::load_skeleton(db, registry, &skin)
            .map_err(|e| invalid(format!("{}: {e}", p.skin)).at("/skin"))?;
        let body = merged_skin(db, &p.meshes)?;
        let proxies = BodyProxies::generate(&skeleton, &body)
            .map_err(|e| invalid(e.to_string()).at("/meshes"))?;
        let text = concordia_scene::write_document(&proxies).map_err(|e| invalid(e.to_string()))?;
        engine.write_text(ctx, "cloth.proxies", &p.path, PROXIES_EXTENSION, &text)?;
        Ok(ClothProxiesResult {
            path: p.path,
            proxies: proxies.proxies.len() as u32,
        })
    }
}

/// The positions and skin of `meshes`, one after another (what proxy fitting reads).
fn merged_skin(db: &mut AssetDb, meshes: &[String]) -> Result<MeshData, ApiError> {
    let mut body = MeshData::default();
    for (i, m) in meshes.iter().enumerate() {
        let at = format!("/meshes/{i}");
        let reference: AssetRef = m
            .parse()
            .map_err(|e| invalid(format!("{m}: {e}")).at(&at))?;
        let mesh = db
            .load_mesh(&reference)
            .map_err(|e| invalid(format!("{m}: {e}")).at(&at))?;
        body.positions.extend(&mesh.positions);
        body.joints.extend(&mesh.joints);
        body.weights.extend(&mesh.weights);
    }
    Ok(body)
}

impl Method for ClothCreate {
    const NAME: &'static str = "cloth.create";
    const MUTATES: bool = true;
    type Params = ClothCreateParams;
    type Result = ClothSummary;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ClothCreateParams,
    ) -> Result<ClothSummary, ApiError> {
        engine.project_file(&p.path, EXTENSION)?;
        let garment = Garment {
            source: p.mesh,
            simulation: SimSpec {
                triangles: p.triangles.unwrap_or(400),
                max_error: p.max_error.unwrap_or(0.01),
            },
            maps: default_maps(),
            tethers: p.tethers.unwrap_or_default(),
            solver: crate::SolverSettings::default(),
        };
        if garment.simulation.triangles == 0 {
            return Err(invalid("`triangles` must be at least 1").at("/triangles"));
        }
        let e = garment.simulation.max_error;
        if !(e.is_finite() && (0.0..=1.0).contains(&e)) {
            return Err(invalid("`max_error` must be from 0 to 1").at("/max_error"));
        }
        let stored = store(engine, &garment).map_err(|e| invalid(e.to_string()).at("/mesh"))?;
        write(engine, ctx, "cloth.create", &p.path, &garment)?;
        summary(&p.path, &garment, &stored)
    }
}

impl Method for ClothInspect {
    const NAME: &'static str = "cloth.inspect";
    const MUTATES: bool = false;
    type Params = ClothInspectParams;
    type Result = ClothSummary;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ClothInspectParams,
    ) -> Result<ClothSummary, ApiError> {
        let garment = read(engine, &p.path)?;
        let stored = store(engine, &garment).map_err(|e| invalid(e.to_string()))?;
        summary(&p.path, &garment, &stored)
    }
}

impl Method for ClothSetMap {
    const NAME: &'static str = "cloth.set_map";
    const MUTATES: bool = true;
    type Params = ClothSetMapParams;
    type Result = ClothSummary;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ClothSetMapParams,
    ) -> Result<ClothSummary, ApiError> {
        let mut garment = read(engine, &p.path)?;
        let stored = store(engine, &garment).map_err(|e| invalid(e.to_string()))?;
        let slot = map_named(&mut garment.maps, &p.map).ok_or_else(|| {
            invalid(format!(
                "no map {:?}; maps: {}",
                p.map,
                MAP_NAMES.join(", ")
            ))
            .at("/map")
        })?;
        *slot = p.value;
        garment
            .validate(stored.derived.sim.positions.len())
            .map_err(|e| invalid(e.to_string()).at("/value"))?;
        write(engine, ctx, "cloth.set_map", &p.path, &garment)?;
        summary(&p.path, &garment, &stored)
    }
}

/// Every vertex skinned (max distance 0) until freed; light, lightly damped cloth.
pub(crate) fn default_maps() -> Maps {
    Maps {
        max_distance: Map::Uniform(0.0),
        backstop_distance: Map::Uniform(0.0),
        backstop_radius: Map::Uniform(0.0),
        stiffness: Map::Uniform(1.0),
        mass: Map::Uniform(0.01),
        damping: Map::Uniform(0.02),
    }
}

/// The maps `cloth.set_map` can set, by name.
pub(crate) const MAP_NAMES: [&str; 6] = [
    "max_distance",
    "backstop_distance",
    "backstop_radius",
    "stiffness",
    "mass",
    "damping",
];

/// The map called `name`.
pub(crate) fn map_named<'a>(maps: &'a mut Maps, name: &str) -> Option<&'a mut Map> {
    match name {
        "max_distance" => Some(&mut maps.max_distance),
        "backstop_distance" => Some(&mut maps.backstop_distance),
        "backstop_radius" => Some(&mut maps.backstop_radius),
        "stiffness" => Some(&mut maps.stiffness),
        "mass" => Some(&mut maps.mass),
        "damping" => Some(&mut maps.damping),
        _ => None,
    }
}

/// The garment's derived data, through the project's DDC and asset database.
pub(crate) fn store(engine: &mut Engine, garment: &Garment) -> Result<Stored, ClothError> {
    let ddc = Ddc::new(engine.project().join(".concordia/ddc"));
    let db = engine.state_mut::<AssetDb>().ok_or_else(|| {
        ClothError::Mesh("cloth needs [assets] (the asset database failed to load)".into())
    })?;
    derived(garment, db, &ddc)
}

/// The garment at `path` (`InvalidParams` at `/path` when missing or malformed).
pub(crate) fn read(engine: &Engine, path: &str) -> Result<Garment, ApiError> {
    let text = engine
        .read_text(path, EXTENSION)?
        .ok_or_else(|| invalid(format!("no garment at {path}")).at("/path"))?;
    concordia_scene::read_document(&text).map_err(|e| invalid(format!("{path}: {e}")).at("/path"))
}

/// Writes `garment` to `path` as one undoable edit.
pub(crate) fn write(
    engine: &mut Engine,
    ctx: &CallCtx,
    label: &str,
    path: &str,
    garment: &Garment,
) -> Result<(), ApiError> {
    let text = concordia_scene::write_document(garment).map_err(|e| invalid(e.to_string()))?;
    engine
        .write_text(ctx, label, path, EXTENSION, &text)
        .map(drop)
}

/// The garment's counts: vertices, triangles, anchors and tethers.
fn summary(path: &str, garment: &Garment, stored: &Stored) -> Result<ClothSummary, ApiError> {
    let sim = &stored.derived.sim;
    let max_distance = garment
        .maps
        .max_distance
        .resolve(sim.positions.len())
        .map_err(|e| invalid(format!("max_distance: {e}")))?;
    let tethers =
        tethers(sim, &max_distance, garment.tethers).map_err(|e| invalid(e.to_string()))?;
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Ok(ClothSummary {
        path: path.to_owned(),
        vertices: count(sim.positions.len()),
        triangles: count(sim.indices.len() / 3),
        anchors: count(max_distance.iter().filter(|&&d| d == 0.0).count()),
        tethers: count(tethers.len()),
        cache_key: stored.key.clone(),
        cached: stored.cached,
    })
}

pub(crate) fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message)
}
