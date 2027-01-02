//! The procgen guest module (`procgen`, M21 21.9): a level made at run time. `procgen.build`
//! makes, once per `procgen.Level`, a grid mesh (the SDK's `MeshBuilder`, one create call), a
//! material instance with a colour parameter, a renderer entity, three omni lights and a decal
//! (M21 21.18, Godot's `Decal.new`);
//! `procgen.wave` rewrites the grid's heights every tick with one `patch_mesh` call;
//! `procgen.pair` shows a two-surface mesh (a red and a green quad, the SDK's `SurfaceMesh`) on
//! each `procgen.Pair` and releases it when asked. The engine types the SDK doesn't mirror are
//! mirrored here field for field (ADR-0062: wire layouts come from shapes).

use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_script_guest::material::{self, DEFAULT_MATERIAL};
use concordia_script_guest::scene::{MeshRenderer, Transform};
use concordia_script_guest::{
    MeshArrays, MeshBuilder, MeshPatch, Module, ModuleDesc, Phase, RunCtx, Surface, SurfaceMesh,
    TransientId, describe_type, export_module, math, processor, value,
};
use serde::{Deserialize, Serialize};

/// A level to build: its grid size and, once built, its assets.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "procgen.Level", default)]
pub struct Level {
    /// Quads per side of the grid.
    pub size: u32,
    /// Whether the per-tick height rewrites are recorded in the play session's log.
    pub record_waves: bool,
    /// The grid mesh (`transient:mesh/…`), once built.
    pub mesh: String,
    /// Its material instance, once built.
    pub material: String,
}

/// A two-surface mesh to show on this entity: its surfaces' meshes and materials once shown.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "procgen.Pair", default)]
pub struct Pair {
    /// The surfaces' meshes (`transient:mesh/…`), once shown.
    pub meshes: Vec<String>,
    /// The surfaces' materials, once shown.
    pub materials: Vec<String>,
    /// Release the surfaces (and stop drawing them).
    pub release: bool,
}

/// The engine's `PcfKernel`, mirrored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "PcfKernel")]
pub enum PcfKernel {
    /// 3×3.
    #[default]
    X3,
    /// 5×5.
    X5,
}

/// The engine's `LocalShadowSettings`, mirrored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "LocalShadowSettings")]
pub struct LocalShadowSettings {
    /// Depth bias.
    pub depth_bias: f32,
    /// Normal bias.
    pub normal_bias: f32,
    /// Filter.
    pub pcf: PcfKernel,
    /// How near the light (m) things cast no shadow.
    pub near: f32,
}

/// The engine's `PointLight`, mirrored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "PointLight")]
pub struct PointLight {
    /// Linear colour.
    pub color: [f32; 3],
    /// Lumens.
    pub intensity_lumens: f32,
    /// Range.
    pub range: f32,
    /// Shadows.
    pub shadows: Option<LocalShadowSettings>,
    /// Source radius.
    pub source_radius: f32,
    /// Distance falloff power (2: inverse square).
    pub falloff_exponent: f32,
    /// Shares reaching GI, the specular highlights and the fog.
    pub scales: LightScales,
}

/// The engine's `LightScales`, mirrored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "LightScales")]
pub struct LightScales {
    /// GI share.
    pub indirect: f32,
    /// Specular share.
    pub specular: f32,
    /// Fog share.
    pub volumetric: f32,
}

/// The engine's `DecalDistanceFade`, mirrored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "DecalDistanceFade")]
pub struct DecalDistanceFade {
    /// Fully shown up to here.
    pub begin: f32,
    /// Gone this much further.
    pub length: f32,
}

/// The engine's `Decal`, mirrored (M21 21.18).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Decal")]
pub struct Decal {
    /// Its Decal-domain material.
    pub material: String,
    /// The box's size; it projects along the entity's −Y.
    pub size: [f32; 3],
    /// Lowest first.
    pub sort_order: i32,
    /// How much of the base colour it replaces.
    pub albedo_mix: f32,
    /// Linear tint; alpha scales coverage.
    pub modulate: [f32; 4],
    /// Emission scale.
    pub emission_energy: f32,
    /// Angle fade (0: off).
    pub normal_fade: f32,
    /// Top fade share.
    pub upper_fade: f32,
    /// Bottom fade share.
    pub lower_fade: f32,
    /// Camera distance fade.
    pub distance_fade: Option<DecalDistanceFade>,
    /// Textures read against a transparent border (soft sides, M21 21.123).
    pub filtered_edges: bool,
}

/// The decal's place: a corner of the grid.
pub const DECAL_AT: [f32; 3] = [1.4, 0.0, 1.4];

/// The grid's half width in metres.
pub const HALF: f32 = 2.0;
/// The grid's base colour (linear).
pub const COLOR: [f32; 4] = [0.9, 0.35, 0.1, 1.0];
/// The pair's surface colours (linear): left red, right green.
pub const PAIR: [[f32; 4]; 2] = [[0.8, 0.0, 0.0, 1.0], [0.0, 0.8, 0.0, 1.0]];
/// The lights' positions.
pub const LIGHTS: [[f32; 3]; 3] = [[-1.5, 1.2, 0.0], [0.0, 1.2, -1.0], [1.5, 1.2, 0.5]];

/// The module.
pub struct Procgen;

impl Module for Procgen {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "procgen".into(),
            version: 1,
            components: vec![describe_type::<Level>(), describe_type::<Pair>()],
            processors: vec![
                processor("procgen.build", Phase::PostPhysics)
                    .writes::<Level>()
                    .build(),
                processor("procgen.wave", Phase::PostPhysics)
                    .reads::<Level>()
                    .after("procgen.build")
                    .build(),
                processor("procgen.pair", Phase::PostPhysics)
                    .writes::<Pair>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "procgen.build" => build(ctx),
            "procgen.wave" => wave(ctx),
            "procgen.pair" => pair(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

/// Builds every level not built yet.
fn build(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut levels: Vec<Level> = ctx.read()?;
    for level in levels.iter_mut().filter(|l| l.mesh.is_empty()) {
        let mesh = grid(level.size).commit(ctx)?;
        let params = vec![material::albedo(COLOR), material::roughness(0.6)];
        let surface = ctx.create_material(DEFAULT_MATERIAL, params)?;
        let renderer = MeshRenderer::new(mesh.to_string(), surface.to_string());
        ctx.spawn(vec![value(&at([0.0; 3]))?, value(&renderer)?]);
        for (i, p) in LIGHTS.into_iter().enumerate() {
            let mut color = [0.3; 3];
            color[i] = 1.0;
            let light = PointLight {
                color,
                intensity_lumens: 1200.0,
                range: 6.0,
                shadows: None,
                source_radius: 0.0,
                falloff_exponent: 2.0,
                scales: LightScales {
                    indirect: 1.0,
                    specular: 1.0,
                    volumetric: 1.0,
                },
            };
            ctx.spawn(vec![value(&at(p))?, value(&light)?]);
        }
        let decal = Decal {
            material: "builtin:material/decal".into(),
            size: [0.8, 2.0, 0.8],
            sort_order: 0,
            albedo_mix: 1.0,
            modulate: [1.0; 4],
            emission_energy: 1.0,
            normal_fade: 0.0,
            upper_fade: 0.0,
            lower_fade: 0.0,
            distance_fade: None,
            filtered_edges: false,
        };
        ctx.spawn(vec![value(&at(DECAL_AT))?, value(&decal)?]);
        level.mesh = mesh.to_string();
        level.material = surface.to_string();
    }
    ctx.write(&levels)
}

/// Rewrites every built level's heights: one patch of all its positions.
fn wave(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let levels: Vec<Level> = ctx.read()?;
    let time = ctx.time();
    for level in levels.iter().filter(|l| !l.mesh.is_empty()) {
        let id: TransientId = level.mesh.parse().map_err(|e| format!("{e}"))?;
        ctx.set_recording(level.record_waves);
        let patch = MeshPatch {
            positions: heights(level.size, time),
            ..MeshPatch::default()
        };
        ctx.patch_mesh(id, patch)?;
    }
    Ok(())
}

/// Shows each pair not shown yet; releases each pair asked to.
fn pair(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut pairs: Vec<Pair> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    for (pair, id) in pairs.iter_mut().zip(ids) {
        match (pair.meshes.is_empty(), pair.release) {
            (true, false) => show_pair(ctx, pair, id)?,
            (false, true) => release_pair(ctx, pair, id)?,
            _ => {}
        }
    }
    ctx.write(&pairs)
}

/// Two quads side by side facing +z, one surface each, drawn unlit in [`PAIR`]'s colours.
fn show_pair(
    ctx: &mut RunCtx<'_>,
    pair: &mut Pair,
    id: concordia_script_guest::EntityId,
) -> Result<(), String> {
    let mut mesh = SurfaceMesh::new();
    for (i, color) in PAIR.into_iter().enumerate() {
        let params = vec![material::albedo(color), material::unlit(true)];
        let surface = ctx.create_material(DEFAULT_MATERIAL, params)?;
        mesh.add_surface(ctx, quad(i as f32 - 1.0), &surface.to_string())?;
    }
    mesh.show(ctx, id)?;
    pair.meshes = mesh.surfaces().iter().map(|s| s.mesh.to_string()).collect();
    pair.materials = mesh.surfaces().iter().map(|s| s.material.clone()).collect();
    Ok(())
}

/// Stops drawing surface 0 and releases every surface's mesh and the pair's materials.
fn release_pair(
    ctx: &mut RunCtx<'_>,
    pair: &mut Pair,
    id: concordia_script_guest::EntityId,
) -> Result<(), String> {
    let surfaces = pair
        .meshes
        .iter()
        .zip(&pair.materials)
        .map(|(m, material)| {
            Ok(Surface {
                mesh: m.parse().map_err(|e| format!("{e}"))?,
                material: material.clone(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    ctx.remove::<MeshRenderer>(id);
    SurfaceMesh::from_surfaces(surfaces)?.release(ctx)?;
    for material in std::mem::take(&mut pair.materials) {
        ctx.release(material.parse().map_err(|e| format!("{e}"))?)?;
    }
    pair.meshes.clear();
    Ok(())
}

/// A unit quad on z = 0 from x = `left`, counter-clockwise seen from +z.
fn quad(left: f32) -> MeshArrays {
    let right = left + 1.0;
    MeshArrays {
        positions: vec![
            [left, 0.0, 0.0],
            [right, 0.0, 0.0],
            [right, 1.0, 0.0],
            [left, 1.0, 0.0],
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..MeshArrays::default()
    }
}

fn at(p: [f32; 3]) -> Transform {
    Transform {
        translation: Vec3::from(p),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

/// The flat grid: `(size + 1)²` vertices on y = 0, two counter-clockwise triangles per quad.
pub fn grid(size: u32) -> MeshBuilder {
    let mut b = MeshBuilder::new();
    let n = size + 1;
    for (x, z) in cells(n) {
        b.set_uv([x as f32 / size as f32, z as f32 / size as f32]);
        b.add_vertex(position(x, z, size, 0.0));
    }
    for (x, z) in cells(size) {
        let v = |dx: u32, dz: u32| (z + dz) * n + x + dx;
        for i in [v(0, 0), v(0, 1), v(1, 1), v(0, 0), v(1, 1), v(1, 0)] {
            b.add_index(i);
        }
    }
    b.generate_normals();
    b
}

/// Every vertex position at `time`: a travelling wave in y.
pub fn heights(size: u32, time: f64) -> Vec<[f32; 3]> {
    cells(size + 1)
        .map(|(x, z)| {
            let phase = x as f64 * 0.6 + z as f64 * 0.3 + time * 3.0;
            position(x, z, size, (0.15 * math::sin(phase)) as f32)
        })
        .collect()
}

/// `(x, z)` for `z` in `0..n`, then `x` in `0..n`.
fn cells(n: u32) -> impl Iterator<Item = (u32, u32)> {
    (0..n).flat_map(move |z| (0..n).map(move |x| (x, z)))
}

fn position(x: u32, z: u32, size: u32, y: f32) -> [f32; 3] {
    let at = |i: u32| (i as f32 / size as f32) * 2.0 * HALF - HALF;
    [at(x), y, at(z)]
}

export_module!(Procgen);
