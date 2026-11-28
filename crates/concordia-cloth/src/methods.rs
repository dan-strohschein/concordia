//! `cloth.create`, `cloth.inspect` and `cloth.set_map`.

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use concordia_assets::AssetDb;
use concordia_core::ddc::Ddc;

use crate::{
    ClothError, EXTENSION, Garment, Map, Maps, SimSpec, Stored, TetherMode, derived, tethers,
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
fn default_maps() -> Maps {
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
const MAP_NAMES: [&str; 6] = [
    "max_distance",
    "backstop_distance",
    "backstop_radius",
    "stiffness",
    "mass",
    "damping",
];

/// The map called `name`.
fn map_named<'a>(maps: &'a mut Maps, name: &str) -> Option<&'a mut Map> {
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
fn store(engine: &mut Engine, garment: &Garment) -> Result<Stored, ClothError> {
    let ddc = Ddc::new(engine.project().join(".concordia/ddc"));
    let db = engine.state_mut::<AssetDb>().ok_or_else(|| {
        ClothError::Mesh("cloth needs [assets] (the asset database failed to load)".into())
    })?;
    derived(garment, db, &ddc)
}

/// The garment at `path` (`InvalidParams` at `/path` when missing or malformed).
fn read(engine: &Engine, path: &str) -> Result<Garment, ApiError> {
    let text = engine
        .read_text(path, EXTENSION)?
        .ok_or_else(|| invalid(format!("no garment at {path}")).at("/path"))?;
    concordia_scene::read_document(&text).map_err(|e| invalid(format!("{path}: {e}")).at("/path"))
}

/// Writes `garment` to `path` as one undoable edit.
fn write(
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

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message)
}
