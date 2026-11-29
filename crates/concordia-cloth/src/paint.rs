//! `cloth.vertices`, `cloth.paint` and `cloth.brush` (M8 8.10c): where a worn garment's
//! simulation vertices are, painting its maps around world points, and the editor's brush view.

use concordia_api::{ApiError, ApiErrorKind, Audience, CallCtx, Engine, Method, WorldSel};
use concordia_command::Actor;
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::methods::{MAP_NAMES, default_maps, invalid, map_named, write};
use crate::module::EngineState;
use crate::view::worn_view;
use crate::{Brush, BrushFalloff, BrushMode, Garment, Map, hit, neighbours, stroke};

/// Where a worn garment's simulation vertices are in the world (simulated in play, skinned in the edit world), with its triangles and optionally one map's values, e.g. to aim cloth.paint or a PerVertex cloth.set_map at a region.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothVertices;

/// `cloth.vertices` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClothVerticesParams {
    /// The wearer (an entity with a WornGarment).
    pub entity: EntityId,
    /// Which world: edit (default) or play.
    #[serde(default)]
    pub world: Option<WorldSel>,
    /// A map to report per vertex (e.g. "max_distance").
    #[serde(default)]
    pub map: Option<String>,
}

/// `cloth.vertices` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothVerticesResult {
    /// The garment file.
    pub garment: String,
    /// Each simulation vertex now, in the world.
    pub positions: Vec<Vec3>,
    /// Each simulation vertex's skinned place, in the world.
    pub skinned: Vec<Vec3>,
    /// The simulation triangles (three vertex indices each).
    pub indices: Vec<u32>,
    /// The map's value per vertex, when one was asked for.
    pub values: Option<Vec<f32>>,
}

/// Paint one of a worn garment's maps around world points (dabs from cloth.vertices or a brush hit): Paint moves values towards `value`, Erase back to the map's default, Smooth towards their neighbours' mean, weighted by the falloff within `radius`; `mirror` also paints each point's mirror image across the wearer's sides. Writes the map PerVertex as cloth.set_map does: one undoable edit (a transaction groups a stroke).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothPaint;

/// `cloth.paint` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClothPaintParams {
    /// The wearer, in the edit world.
    pub entity: EntityId,
    /// The map's name (max_distance, backstop_distance, backstop_radius, stiffness, mass or damping).
    pub map: String,
    /// The dabs' centres, in the world.
    pub at: Vec<Vec3>,
    /// What the dabs do (default Paint).
    #[serde(default)]
    pub mode: Option<BrushMode>,
    /// The value painted (required for Paint).
    #[serde(default)]
    pub value: Option<f32>,
    /// The brush's radius (m, more than 0).
    pub radius: f32,
    /// How each dab fades (default Smooth).
    #[serde(default)]
    pub falloff: Option<BrushFalloff>,
    /// Also paint across the wearer's sides (its x = 0 plane).
    #[serde(default)]
    pub mirror: Option<bool>,
    /// Who is painting (required; logged).
    pub actor: Option<Actor>,
}

/// `cloth.paint` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothPainted {
    /// The garment file.
    pub path: String,
    /// Values the stroke changed (counted once per dab).
    pub changed: u32,
    /// Vertices with max distance 0 afterwards (skinned exactly).
    pub anchors: u32,
}

/// Show a worn garment tinted by one of its maps, and the brush ring where a ray from the viewport meets it, in the `garment_paint` debug layer (no entity: off). Returns the hit and the tint's legend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothBrush;

/// `cloth.brush` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClothBrushParams {
    /// The wearer (none: the layer draws nothing).
    #[serde(default)]
    pub entity: Option<EntityId>,
    /// Which world: edit (default) or play.
    #[serde(default)]
    pub world: Option<WorldSel>,
    /// The map shown (default max_distance).
    #[serde(default)]
    pub map: Option<String>,
    /// The pointer ray's origin (from viewport.pointer_ray).
    #[serde(default)]
    pub origin: Option<Vec3>,
    /// The pointer ray's direction.
    #[serde(default)]
    pub direction: Option<Vec3>,
    /// The ring's radius (m; default 0.15).
    #[serde(default)]
    pub radius: Option<f32>,
    /// Also draw the mirrored ring.
    #[serde(default)]
    pub mirror: Option<bool>,
}

/// `cloth.brush` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClothBrushResult {
    /// Where the ray meets the garment, if it does.
    pub hit: Option<Vec3>,
    /// The garment's normal there, facing the ray.
    pub normal: Option<Vec3>,
    /// What the tint's colours mean.
    pub legend: Option<MapLegend>,
}

/// A map's tint: the values at its two ends, their unit and labels, and their sRGB colours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MapLegend {
    /// The map.
    pub map: String,
    /// The value tinted `low_color`.
    pub low: f32,
    /// The value tinted `high_color` (and above).
    pub high: f32,
    /// The values' unit ("m", "kg" or "").
    pub unit: String,
    /// What the low end means.
    pub low_label: String,
    /// What the high end means.
    pub high_label: String,
    /// The low end's colour (sRGB).
    pub low_color: [f32; 3],
    /// The high end's colour (sRGB).
    pub high_color: [f32; 3],
}

/// The default brush radius (m).
const RADIUS: f32 = 0.15;

/// What the `garment_paint` layer draws: one garment tinted by a map, and the brush ring.
#[derive(Debug, Clone)]
pub(crate) struct BrushView {
    /// The world it is drawn in.
    pub world: WorldSel,
    /// The wearer.
    pub entity: EntityId,
    /// The map shown.
    pub map: String,
    /// The tint's legend.
    pub legend: MapLegend,
    /// The simulation vertices, in the world.
    pub positions: Vec<Vec3>,
    /// The simulation triangles.
    pub indices: Vec<u32>,
    /// The map's value per vertex.
    pub values: Vec<f32>,
    /// Where the ring is: the hit and the surface's normal there.
    pub ring: Option<(Vec3, Vec3)>,
    /// The ring's radius.
    pub radius: f32,
    /// The wearer's frame, when the mirrored ring is drawn.
    pub mirror: Option<Mat4>,
}

/// Each map's tint: its range, unit and labels (the low end, then the high end).
const LEGENDS: [(&str, f32, f32, &str, &str, &str); 6] = [
    ("max_distance", 0.0, 0.25, "m", "skinned", "free"),
    ("backstop_distance", 0.0, 0.1, "m", "on the skin", "behind"),
    ("backstop_radius", 0.0, 0.1, "m", "none", "large"),
    ("stiffness", 0.0, 1.0, "", "loose", "stiff"),
    ("mass", 0.0, 0.05, "kg", "light", "heavy"),
    ("damping", 0.0, 1.0, "", "free", "damped"),
];
/// The tint's ends (sRGB): blue, to orange.
const LOW_COLOR: [f32; 3] = [0.16, 0.42, 0.95];
const HIGH_COLOR: [f32; 3] = [1.0, 0.5, 0.1];

/// The legend of the map called `name`, if there is one.
pub(crate) fn legend(name: &str) -> Option<MapLegend> {
    let &(map, low, high, unit, low_label, high_label) =
        LEGENDS.iter().find(|(m, ..)| *m == name)?;
    Some(MapLegend {
        map: map.to_owned(),
        low,
        high,
        unit: unit.to_owned(),
        low_label: low_label.to_owned(),
        high_label: high_label.to_owned(),
        low_color: LOW_COLOR,
        high_color: HIGH_COLOR,
    })
}

impl MapLegend {
    /// The tint of `value` (sRGB): `low_color` at `low` to `high_color` at `high` and above.
    pub fn color(&self, value: f32) -> [f32; 3] {
        let span = self.high - self.low;
        let t = match span > 0.0 && value.is_finite() {
            true => ((value - self.low) / span).clamp(0.0, 1.0),
            false => 0.0,
        };
        [0, 1, 2].map(|k| self.low_color[k] + (self.high_color[k] - self.low_color[k]) * t)
    }
}

impl Method for ClothVertices {
    const NAME: &'static str = "cloth.vertices";
    const MUTATES: bool = false;
    type Params = ClothVerticesParams;
    type Result = ClothVerticesResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ClothVerticesParams,
    ) -> Result<ClothVerticesResult, ApiError> {
        let view = worn_view(engine, p.world.unwrap_or_default(), p.entity)?;
        let values = match &p.map {
            Some(name) => Some(values_of(&view.garment, name, view.positions.len())?),
            None => None,
        };
        Ok(ClothVerticesResult {
            garment: view.path,
            positions: view.positions,
            skinned: view.skinned,
            indices: view.sim.indices,
            values,
        })
    }
}

/// The map `name`'s value per vertex of `vertices` (`InvalidParams` at `/map` for no such map).
fn values_of(garment: &Garment, name: &str, vertices: usize) -> Result<Vec<f32>, ApiError> {
    let mut maps = garment.maps.clone();
    let map = map_named(&mut maps, name).ok_or_else(|| no_map(name))?;
    map.resolve(vertices)
        .map_err(|e| invalid(format!("{name}: {e}")).at("/map"))
}

fn no_map(name: &str) -> ApiError {
    invalid(format!("no map {name:?}; maps: {}", MAP_NAMES.join(", "))).at("/map")
}

/// The value `Erase` returns the map `name` to: a new garment's.
fn erased(name: &str) -> Result<f32, ApiError> {
    let mut maps = default_maps();
    match map_named(&mut maps, name) {
        Some(Map::Uniform(v)) => Ok(*v),
        _ => Err(no_map(name)),
    }
}

impl Method for ClothPaint {
    const NAME: &'static str = "cloth.paint";
    const MUTATES: bool = true;
    type Params = ClothPaintParams;
    type Result = ClothPainted;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ClothPaintParams,
    ) -> Result<ClothPainted, ApiError> {
        let brush = brush_of(&p)?;
        let erased = erased(&p.map)?;
        let mut view = worn_view(engine, WorldSel::edit, p.entity)?;
        let n = view.skinned.len();
        let mut values = values_of(&view.garment, &p.map, n)?;
        let near = neighbours(n, &view.sim.indices).map_err(|e| invalid(e.to_string()))?;
        let mirror = p.mirror.unwrap_or(false).then_some(view.frame);
        let changed = stroke(
            &mut values,
            &view.skinned,
            &near,
            &p.at,
            &brush,
            erased,
            mirror,
        )
        .map_err(|e| invalid(e.to_string()).at("/at"))?;
        let slot = map_named(&mut view.garment.maps, &p.map).ok_or_else(|| no_map(&p.map))?;
        *slot = Map::PerVertex(values.clone());
        view.garment
            .validate(n)
            .map_err(|e| invalid(e.to_string()).at("/value"))?;
        write(engine, ctx, "cloth.paint", &view.path, &view.garment)?;
        retint(engine, p.entity, &p.map, &values);
        let anchors = values_of(&view.garment, "max_distance", n)?
            .iter()
            .filter(|&&d| d == 0.0)
            .count();
        Ok(ClothPainted {
            path: view.path,
            changed: changed as u32,
            anchors: anchors as u32,
        })
    }
}

/// The stroke's brush, checked: a positive radius, a value for `Paint`, finite dab centres.
fn brush_of(p: &ClothPaintParams) -> Result<Brush, ApiError> {
    if !(p.radius.is_finite() && p.radius > 0.0) {
        let message = format!("radius {} must be finite and more than 0", p.radius);
        return Err(invalid(message).at("/radius"));
    }
    let mode = p.mode.unwrap_or_default();
    let value = match (mode, p.value) {
        (BrushMode::Paint, None) => return Err(invalid("Paint needs a `value`").at("/value")),
        (_, v) => v.unwrap_or(0.0),
    };
    if p.at.is_empty() || p.at.iter().any(|a| !a.is_finite()) {
        return Err(invalid("`at` needs one or more finite points").at("/at"));
    }
    let brush = Brush {
        mode,
        value,
        radius: p.radius,
        falloff: p.falloff.unwrap_or_default(),
    };
    brush
        .validate()
        .map_err(|e| invalid(e.to_string()).at("/value"))?;
    Ok(brush)
}

/// Updates the brush view's tint after `entity`'s `map` was painted to `values`.
fn retint(engine: &mut Engine, entity: EntityId, map: &str, values: &[f32]) {
    let view = engine
        .state_mut::<EngineState>()
        .and_then(|s| s.brush.as_mut())
        .filter(|b| b.entity == entity && b.map == map && b.world == WorldSel::edit);
    if let Some(view) = view {
        view.values = values.to_vec();
    }
}

impl Method for ClothBrush {
    const NAME: &'static str = "cloth.brush";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::editor;
    type Params = ClothBrushParams;
    type Result = ClothBrushResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ClothBrushParams,
    ) -> Result<ClothBrushResult, ApiError> {
        let view = match p.entity {
            Some(entity) => Some(brush_view(engine, entity, &p)?),
            None => None,
        };
        let result = ClothBrushResult {
            hit: view.as_ref().and_then(|v| v.ring.map(|r| r.0)),
            normal: view.as_ref().and_then(|v| v.ring.map(|r| r.1)),
            legend: view.as_ref().map(|v| v.legend.clone()),
        };
        let state = engine
            .state_mut::<EngineState>()
            .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "[cloth] has no state"))?;
        state.brush = view;
        Ok(result)
    }
}

/// The brush view `p` asks for on `entity`'s garment.
fn brush_view(
    engine: &mut Engine,
    entity: EntityId,
    p: &ClothBrushParams,
) -> Result<BrushView, ApiError> {
    let map = p.map.clone().unwrap_or_else(|| "max_distance".to_owned());
    let legend = legend(&map).ok_or_else(|| no_map(&map))?;
    let radius = p.radius.unwrap_or(RADIUS);
    if !(radius.is_finite() && radius > 0.0) {
        let message = format!("radius {radius} must be finite and more than 0");
        return Err(invalid(message).at("/radius"));
    }
    let world = p.world.unwrap_or_default();
    let view = worn_view(engine, world, entity)?;
    let values = values_of(&view.garment, &map, view.positions.len())?;
    let ring = match (p.origin, p.direction) {
        (Some(o), Some(d)) => hit(&view.positions, &view.sim.indices, o, d),
        _ => None,
    };
    Ok(BrushView {
        world,
        entity,
        map,
        legend,
        ring: ring.map(|h| (h.point, h.normal)),
        radius,
        mirror: p.mirror.unwrap_or(false).then_some(view.frame),
        positions: view.positions,
        indices: view.sim.indices,
        values,
    })
}
