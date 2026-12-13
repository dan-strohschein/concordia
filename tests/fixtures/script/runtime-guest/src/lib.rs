//! The runtime guest module (`runtime`, M21 21.43): `runtime.warp` teleports physics-driven
//! entities from a script; `runtime.measure` reads widgets' laid-out geometry.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_script_guest::scene::Transform;
use concordia_script_guest::ui::UiGeometry;
use concordia_script_guest::{
    Module, ModuleDesc, Phase, RunCtx, describe_type, export_module, processor,
};
use serde::{Deserialize, Serialize};

/// A teleport to make once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "runtime.Warp", default)]
pub struct Warp {
    /// Where to.
    pub to: [f32; 3],
    /// Drop the velocity too.
    pub stop: bool,
    /// Whether it was made.
    pub done: bool,
}

/// What a widget's script read of the layout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "runtime.Measure", default)]
pub struct Measure {
    /// Another widget to read through a lookup.
    pub other: Option<EntityId>,
    /// Its own geometry, as read.
    pub own: UiGeometry,
    /// The other widget's, as read.
    pub seen: UiGeometry,
    /// Runs that saw the other widget's geometry.
    pub ticks: u32,
}

/// The module.
pub struct Runtime;

impl Module for Runtime {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "runtime".into(),
            version: 1,
            components: vec![describe_type::<Warp>(), describe_type::<Measure>()],
            processors: vec![
                processor("runtime.warp", Phase::PostPhysics)
                    .reads::<Transform>()
                    .writes::<Warp>()
                    .build(),
                processor("runtime.measure", Phase::PostPhysics)
                    .reads::<UiGeometry>()
                    .writes::<Measure>()
                    .looks_up::<UiGeometry>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "runtime.warp" => warp(ctx),
            "runtime.measure" => measure(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

/// Teleports each pending warp's entity, keeping its rotation and scale.
fn warp(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let transforms: Vec<Transform> = ctx.read()?;
    let mut warps: Vec<Warp> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    for ((warp, t), id) in warps.iter_mut().zip(&transforms).zip(ids) {
        if warp.done {
            continue;
        }
        let to = Transform {
            translation: Vec3::from_array(warp.to),
            ..*t
        };
        match warp.stop {
            true => ctx.teleport_and_stop(id, &to)?,
            false => ctx.teleport(id, &to)?,
        }
        warp.done = true;
    }
    ctx.write(&warps)
}

/// Copies each widget's own geometry and its `other`'s.
fn measure(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let own: Vec<UiGeometry> = ctx.read()?;
    let mut measures: Vec<Measure> = ctx.read()?;
    for (m, g) in measures.iter_mut().zip(own) {
        m.own = g;
        if let Some(seen) = m
            .other
            .map(|o| ctx.cached_geometry(o))
            .transpose()?
            .flatten()
        {
            m.seen = seen;
            m.ticks += 1;
        }
    }
    ctx.write(&measures)
}

export_module!(Runtime);
