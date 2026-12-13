//! The effects guest module (`effects`, M21 21.40): custom materials and particle effects driven
//! from a script. `effects.look` makes a material instance with named parameters and a texture
//! array; `effects.show` spawns effects (on, attached to and away from its entity) and runs one
//! command a tick on the entity's own effect.

use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_script_guest::protocol::AssetRef;
use concordia_script_guest::scene::Transform;
use concordia_script_guest::vfx::{EffectFinish, Value, VfxEffect};
use concordia_script_guest::{
    Module, ModuleDesc, ParamValue, Phase, PixelFormat, RunCtx, TextureImage, describe_type,
    export_module, processor,
};
use serde::{Deserialize, Serialize};

/// A material instance to make: its parent and, once made, the instance and its texture array.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "effects.Look", default)]
pub struct Look {
    /// The parent material (with parameters `glow`, `speed` and the array `tiles`).
    pub parent: String,
    /// The instance (`transient:material/…`), once made.
    pub material: String,
    /// The texture array (`transient:texture/…`), once made.
    pub array: String,
    /// Its layer count.
    pub layers: u32,
}

/// Effects to show around this entity, and one command for its own effect.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "effects.Show", default)]
pub struct Show {
    /// The `.vfx.ron` effect.
    pub effect: String,
    /// Whether the effects were spawned.
    pub spawned: bool,
    /// `off`, `on`, `restart`, `param` or `burst`, run once (then cleared).
    pub command: String,
}

/// The `glow` colour set on the instance (linear).
pub const GLOW: [f32; 3] = [1.0, 0.5, 0.25];
/// The `speed` set on the instance.
pub const SPEED: f32 = 2.0;
/// The layers' colours (sRGB bytes): red, then green.
pub const LAYERS: [[u8; 4]; 2] = [[255, 0, 0, 255], [0, 255, 0, 255]];
/// The effect parameter `param` sets.
pub const SIZE: f32 = 3.0;
/// Where the free effect is spawned.
pub const AWAY: [f32; 3] = [2.0, 0.0, 0.0];

/// The module.
pub struct Effects;

impl Module for Effects {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "effects".into(),
            version: 1,
            components: vec![describe_type::<Look>(), describe_type::<Show>()],
            processors: vec![
                processor("effects.look", Phase::PostPhysics)
                    .writes::<Look>()
                    .build(),
                processor("effects.show", Phase::PostPhysics)
                    .writes::<Show>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "effects.look" => look(ctx),
            "effects.show" => show(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

/// Makes each look's instance, sets its parameters by name and binds its texture array.
fn look(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut looks: Vec<Look> = ctx.read()?;
    for look in looks.iter_mut().filter(|l| l.material.is_empty()) {
        let id = ctx.create_material(&look.parent, Vec::new())?;
        ctx.set_parameter(id, "glow", ParamValue::Vector(GLOW.to_vec()))?;
        ctx.set_parameter(id, "speed", ParamValue::Scalar(SPEED))?;
        let layers: Vec<TextureImage> = LAYERS.iter().map(|c| layer(*c)).collect();
        let array = ctx.create_texture_array(&layers)?;
        ctx.set_texture_array_parameter(id, "tiles", &array)?;
        look.material = id.to_string();
        look.array = array.id.to_string();
        look.layers = array.layers();
    }
    ctx.write(&looks)
}

/// A 2×2 layer of one colour.
fn layer(color: [u8; 4]) -> TextureImage {
    TextureImage {
        width: 2,
        height: 2,
        format: PixelFormat::Rgba8Srgb,
        bytes: color.repeat(4),
    }
}

/// Spawns each show's effects once, then runs its command on the entity's own effect.
fn show(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut shows: Vec<Show> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    for (show, id) in shows.iter_mut().zip(ids) {
        let effect: AssetRef = show.effect.parse().map_err(|e| format!("{e}"))?;
        if !show.spawned {
            ctx.insert(id, &VfxEffect::new(effect.clone()))?;
            let attached = VfxEffect::new(effect.clone()).with_finish(EffectFinish::Despawn);
            ctx.spawn_effect_attached(&attached, id, at([0.0; 3]))?;
            let free = VfxEffect::new(effect).with_finish(EffectFinish::Stop);
            ctx.spawn_effect(&free, at(AWAY))?;
            show.spawned = true;
            continue;
        }
        match std::mem::take(&mut show.command).as_str() {
            "" => {}
            "off" => ctx.set_effect_active(id, false)?,
            "on" => ctx.set_effect_active(id, true)?,
            "restart" => ctx.restart_effect(id)?,
            "param" => ctx.set_effect_parameter(id, "size", Value::F32(SIZE))?,
            "burst" => ctx.burst_effect(id, "puff", 8)?,
            other => return Err(format!("unknown command {other}")),
        }
    }
    ctx.write(&shows)
}

fn at(p: [f32; 3]) -> Transform {
    Transform {
        translation: Vec3::from_array(p),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

export_module!(Effects);
