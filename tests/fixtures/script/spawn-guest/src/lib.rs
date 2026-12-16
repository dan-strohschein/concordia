//! The spawn guest module (`spawnr`, M21 21.41): run-time content the Unreal way. On its first
//! tick `spawnr.drive` (on each `spawnr.Probe`):
//! - spawns the scene its probe names by `res://` path (`SpawnActor` of a soft class path,
//!   Godot's `load(path).instantiate()`) at x = 3, z = -2, turned 90° about Y, with `spawnr.Mark
//!   { n: 7 }` on its `Lid` node; in the same run it gives the root `spawnr.Owner` and the name
//!   `chosen` (the deferred-spawn rule keeps them over the scene's);
//! - builds a 10 m ground quad at x = -20 and gives it static triangle-mesh collision from its
//!   mesh arrays (`bUseComplexAsSimpleCollision`, `create_trimesh_collision`), and a 5 × 5
//!   height field 1 m high at x = 20 (`HeightMapShape3D`).
//!
//! `spawnr.ground` lowers the quad to y = -1 on its 90th tick by giving it a new collider.

use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_script_guest::physics::{Collider, ColliderShape};
use concordia_script_guest::scene::{Name, Transform};
use concordia_script_guest::{
    MeshArrays, Module, ModuleDesc, Phase, RunCtx, SpawnOptions, SpawnTransform, Target,
    describe_type, export_module, processor, value,
};
use serde::{Deserialize, Serialize};

/// What the probe spawns and what went wrong.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "spawnr.Probe", default)]
pub struct Probe {
    /// Ticks run.
    pub ticks: u32,
    /// The scene to spawn (`res://…`).
    pub prefab: String,
    /// Errors the SDK returned.
    pub errors: Vec<String>,
}

/// A value the spawn puts on one of the scene's nodes.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "spawnr.Mark", default)]
pub struct Mark {
    /// A number.
    pub n: u32,
}

/// Set on the spawned root in the same run.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "spawnr.Owner", default)]
pub struct Owner {
    /// Who.
    pub by: String,
}

/// The script-made ground: ticks seen.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "spawnr.Ground", default)]
pub struct Ground {
    /// Ticks seen.
    pub ticks: u32,
}

/// The module.
pub struct Spawner;

impl Module for Spawner {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "spawnr".into(),
            version: 1,
            components: vec![
                describe_type::<Probe>(),
                describe_type::<Mark>(),
                describe_type::<Owner>(),
                describe_type::<Ground>(),
            ],
            processors: vec![
                processor("spawnr.drive", Phase::PrePhysics)
                    .writes::<Probe>()
                    .build(),
                processor("spawnr.ground", Phase::PrePhysics)
                    .writes::<Ground>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "spawnr.drive" => drive(ctx),
            "spawnr.ground" => ground(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

fn drive(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut probes: Vec<Probe> = ctx.read()?;
    for probe in &mut probes {
        if probe.ticks == 0
            && let Err(e) = first_tick(ctx, &probe.prefab)
        {
            probe.errors.push(e);
        }
        probe.ticks += 1;
    }
    ctx.write(&probes)
}

fn first_tick(ctx: &mut RunCtx<'_>, prefab: &str) -> Result<(), String> {
    let place = SpawnTransform {
        translation: Vec3::new(3.0, 0.0, -2.0),
        rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        scale: Vec3::ONE,
    };
    let options = SpawnOptions::default()
        .at(place)
        .set("Lid", &Mark { n: 7 })?;
    let root = ctx.spawn_prefab_with(prefab, options)?;
    ctx.insert(root, &Owner { by: "drive".into() })?;
    ctx.insert(root, &Name("chosen".into()))?;
    let quad = spawn_at(ctx, Vec3::new(-20.0, 0.0, 0.0), true)?;
    let shape = ColliderShape::tri_mesh(&quad_arrays(0.0))?;
    ctx.set_static_collision(quad, &Collider::new(shape, 0))?;
    let field = spawn_at(ctx, Vec3::new(20.0, 0.0, 0.0), false)?;
    let heights = ColliderShape::height_field(5, 5, 2.5, vec![1.0; 25])?;
    ctx.set_static_collision(field, &Collider::new(heights, 0))
}

fn spawn_at(ctx: &mut RunCtx<'_>, at: Vec3, ground: bool) -> Result<Target, String> {
    let transform = Transform {
        translation: at,
        ..Transform::default()
    };
    let mut components = vec![value(&transform)?];
    if ground {
        components.push(value(&Ground::default())?);
    }
    Ok(ctx.spawn(components))
}

/// A 10 m square at height `y`, facing up.
fn quad_arrays(y: f32) -> MeshArrays {
    MeshArrays {
        positions: vec![
            [-5.0, y, -5.0],
            [5.0, y, -5.0],
            [5.0, y, 5.0],
            [-5.0, y, 5.0],
        ],
        indices: vec![0, 3, 1, 1, 3, 2],
        ..MeshArrays::default()
    }
}

fn ground(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut grounds: Vec<Ground> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    for (g, id) in grounds.iter_mut().zip(ids) {
        g.ticks += 1;
        if g.ticks == 90 {
            let lowered = ColliderShape::tri_mesh(&quad_arrays(-1.0))?;
            ctx.set_static_collision(id, &Collider::new(lowered, 0))?;
        }
    }
    ctx.write(&grounds)
}

export_module!(Spawner);
