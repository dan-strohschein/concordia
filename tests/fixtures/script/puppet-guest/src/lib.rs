//! The puppet guest module (`puppet`, M21 21.39): a gameplay script drives animation,
//! attachments and looks, and reads model meshes, the Unreal way. `puppet.drive` runs on each
//! skinned body with a `puppet.Probe`:
//! - tick 0: resolves the model by the path it was imported from (`res://models/character.fbx`)
//!   and reads its bounds, surfaces and the first surface's streams; loops `Walk`; attaches
//!   `sword` to bone `hand.R` with an offset; draws the first surface's material over the body;
//!   flashes the body's `flash` parameter; sends `rival`'s state machine travelling to `walk`;
//! - tick 10: plays `Hit` as a montage over the walk;
//! - tick 40: enters `rival`'s `death` state at once;
//! - tick 60: plays `Attack` once (its end raises `AnimFinished`).
//!
//! Every tick it records the montage's position, the rival's state and the signals it got.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_script_guest::{
    AnimFinished, AnimGraphPlayer, AnimMontage, BoneAttachment, BoneOffset, Module, ModuleDesc,
    MontageEnded, Phase, RunCtx, describe_type, export_module, processor,
};
use serde::{Deserialize, Serialize};

/// The model's Godot path.
const MODEL: &str = "res://models/character.fbx";
/// The rival's state machine.
const MACHINE: &str = "moves";

/// What the probe read and which entities it acts on.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "puppet.Probe", default)]
pub struct Probe {
    /// Ticks run.
    pub ticks: u32,
    /// The entity attached to the hand.
    pub sword: Option<EntityId>,
    /// A second character driven by its graph.
    pub rival: Option<EntityId>,
    /// The model's reference, as text.
    pub model: String,
    /// The model's bounds.
    pub min: Vec3,
    /// The model's bounds.
    pub max: Vec3,
    /// Its surfaces.
    pub surfaces: u32,
    /// Its surfaces that name a material.
    pub with_material: u32,
    /// The first surface's vertex count, read from its streams.
    pub vertices: u32,
    /// The first surface's index count, read from its streams.
    pub indices: u32,
    /// The montage's position each tick it played.
    pub montage: Vec<f32>,
    /// The rival's state each tick.
    pub states: Vec<String>,
    /// `MontageEnded` signals, as `clip-tail:interrupted`.
    pub ended: Vec<String>,
    /// The ticks `AnimFinished` arrived.
    pub finished: Vec<u32>,
    /// Errors the SDK returned.
    pub errors: Vec<String>,
}

/// The module.
pub struct Puppet;

impl Module for Puppet {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "puppet".into(),
            version: 1,
            components: vec![describe_type::<Probe>()],
            processors: vec![
                processor("puppet.drive", Phase::PrePhysics)
                    .writes::<Probe>()
                    .receives::<MontageEnded>()
                    .receives::<AnimFinished>()
                    .looks_up::<AnimMontage>()
                    .looks_up::<AnimGraphPlayer>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "puppet.drive" => drive(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

fn drive(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut probes: Vec<Probe> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    let ended = ctx.signals::<MontageEnded>()?;
    let finished = ctx.signals::<AnimFinished>()?;
    for (probe, body) in probes.iter_mut().zip(ids) {
        for (_, e) in ended.iter().filter(|(id, _)| *id == body) {
            probe
                .ended
                .push(format!("{}:{}", tail(&e.clip.to_string()), e.interrupted));
        }
        for _ in finished.iter().filter(|(id, _)| *id == body) {
            probe.finished.push(probe.ticks);
        }
        let result = step(ctx, probe, body);
        if let Err(e) = result {
            probe.errors.push(e);
        }
        record(ctx, probe, body);
        probe.ticks += 1;
    }
    ctx.write(&probes)
}

/// What tick `probe.ticks` does.
fn step(ctx: &mut RunCtx<'_>, probe: &mut Probe, body: EntityId) -> Result<(), String> {
    match probe.ticks {
        0 => first_tick(ctx, probe, body),
        10 => {
            let hit = clip(ctx, "Hit")?;
            ctx.montage_play(body, &AnimMontage::new(hit).blends(0.05, 0.05))
        }
        40 => match probe.rival {
            Some(rival) => ctx.start_state(rival, MACHINE, "death"),
            None => Ok(()),
        },
        60 => {
            let attack = clip(ctx, "Attack")?;
            ctx.play_clip(body, attack, false)
        }
        _ => Ok(()),
    }
}

fn first_tick(ctx: &mut RunCtx<'_>, probe: &mut Probe, body: EntityId) -> Result<(), String> {
    let model = ctx.asset_ref(MODEL)?;
    probe.model = model.to_string();
    let info = ctx.mesh_info(&model)?;
    probe.min = info.min;
    probe.max = info.max;
    probe.surfaces = info.surfaces.len() as u32;
    probe.with_material = info
        .surfaces
        .iter()
        .filter(|s| s.material.is_some())
        .count() as u32;
    let first = info.surfaces.first().ok_or("the model has no surface")?;
    let arrays = ctx.mesh_arrays(&first.mesh)?;
    probe.vertices = arrays.positions.len() as u32;
    probe.indices = arrays.indices.len() as u32;
    let walk = clip(ctx, "Walk")?;
    ctx.play_clip(body, walk, true)?;
    if let Some(sword) = probe.sword {
        let offset = BoneOffset {
            translation: Vec3::new(0.0, 0.1, 0.0),
            ..BoneOffset::default()
        };
        let attachment = BoneAttachment {
            offset,
            ..BoneAttachment::new("hand.R")
        };
        ctx.attach_to_bone(sword, body, &attachment)?;
    }
    if let Some(material) = first.material.clone() {
        ctx.set_material_overlay(body, material)?;
    }
    ctx.flash_material_scalar(body, "flash", 1.0, 0.0, 0.25)?;
    if let Some(rival) = probe.rival {
        ctx.travel_state(rival, MACHINE, "walk")?;
    }
    Ok(())
}

/// The character's clip `name`, by the model's path.
fn clip(ctx: &RunCtx<'_>, name: &str) -> Result<concordia_script_guest::AssetRef, String> {
    ctx.asset_ref(&format!("{MODEL}#clip/Character|{name}"))
}

/// Records the montage's position and the rival's state.
fn record(ctx: &RunCtx<'_>, probe: &mut Probe, body: EntityId) {
    if let Ok(Some(m)) = ctx.montage(body) {
        probe.montage.push(m.time);
    }
    let state = probe
        .rival
        .and_then(|r| ctx.find_component::<AnimGraphPlayer>(r).ok().flatten())
        .and_then(|g| g.current_state(MACHINE).map(str::to_owned))
        .unwrap_or_default();
    probe.states.push(state);
}

/// The part of a clip reference after its last `|`.
fn tail(clip: &str) -> &str {
    clip.rsplit('|').next().unwrap_or(clip)
}

export_module!(Puppet);
