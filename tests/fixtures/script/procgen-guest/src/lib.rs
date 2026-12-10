//! The procgen guest module (`procgen`, M21 21.9): a level made at run time. `procgen.build`
//! makes, once per `procgen.Level`, a grid mesh (the SDK's `MeshBuilder`, one create call), a
//! material instance with a colour parameter, a renderer entity and three omni lights;
//! `procgen.wave` rewrites the grid's heights every tick with one `patch_mesh` call. The engine
//! types are mirrored field for field (ADR-0062: wire layouts come from shapes).

use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_script_guest::material::{self, DEFAULT_MATERIAL};
use concordia_script_guest::{
    MeshBuilder, MeshPatch, Module, ModuleDesc, Phase, RunCtx, TransientId, describe_type,
    export_module, math, processor, value,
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

/// The engine's `Transform`, mirrored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Transform")]
pub struct Transform {
    /// Position.
    pub translation: Vec3,
    /// Orientation.
    pub rotation: Quat,
    /// Scale.
    pub scale: Vec3,
}

/// The engine's `Mobility`, mirrored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Mobility")]
pub enum Mobility {
    /// By motion.
    #[default]
    Auto,
    /// Static.
    Static,
    /// Movable.
    Movable,
}

/// The engine's `MeshRenderer`, mirrored (asset references as text).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "MeshRenderer")]
pub struct MeshRenderer {
    /// The mesh.
    pub mesh: String,
    /// The material.
    pub material: String,
    /// Casts shadows.
    pub cast_shadows: bool,
    /// Mobility hint.
    pub mobility: Mobility,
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
}

/// The grid's half width in metres.
pub const HALF: f32 = 2.0;
/// The grid's base colour (linear).
pub const COLOR: [f32; 4] = [0.9, 0.35, 0.1, 1.0];
/// The lights' positions.
pub const LIGHTS: [[f32; 3]; 3] = [[-1.5, 1.2, 0.0], [0.0, 1.2, -1.0], [1.5, 1.2, 0.5]];

/// The module.
pub struct Procgen;

impl Module for Procgen {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "procgen".into(),
            version: 1,
            components: vec![describe_type::<Level>()],
            processors: vec![
                processor("procgen.build", Phase::PostPhysics)
                    .writes::<Level>()
                    .build(),
                processor("procgen.wave", Phase::PostPhysics)
                    .reads::<Level>()
                    .after("procgen.build")
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "procgen.build" => build(ctx),
            "procgen.wave" => wave(ctx),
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
        let renderer = MeshRenderer {
            mesh: mesh.to_string(),
            material: surface.to_string(),
            cast_shadows: true,
            mobility: Mobility::Auto,
        };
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
            };
            ctx.spawn(vec![value(&at(p))?, value(&light)?]);
        }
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
