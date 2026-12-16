//! Particle effects' gameplay side (M21 21.40, ADR-0455; moved from `concordia-sparx`, which
//! re-exports every type where it was): the `VfxEffect` component (Niagara's
//! `UNiagaraComponent`), its parameter overrides (`SetVariableFloat` / `Vec3` / `LinearColor`),
//! the `VfxBurst` signal and the typed literals effects declare, so gameplay scripts spawn and
//! edit effects with the engine's own types.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::reference::AssetRef;

/// Where a module argument (or a spawn rate) takes its value from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum ParamValue {
    /// A literal value.
    Lit(Value),
    /// An effect parameter, scaled.
    Param {
        /// The parameter's name.
        name: String,
        /// A factor applied to the parameter.
        #[serde(default = "one")]
        scale: f32,
    },
    /// A curve or gradient, sampled over the particle's normalized age: keys as text
    /// (`"0.0: 1.0, 1.0: 0.0"`) or a curve asset (`asset:<id>`).
    Curve(String),
    /// A texture asset, for a `U32` parameter of a module using the `texture` interface.
    Texture(String),
    /// In `VfxEffect.params` only: the value of a component field on the effect's entity,
    /// `"Component/field"` (a JSON Pointer after the component's name), read every tick.
    Bind(String),
    /// In `VfxEffect.params` only, for a `U32` parameter: an entity whose transform the
    /// `transform` interface passes (the parameter holds its index there).
    Entity(EntityId),
    /// A value drawn uniformly per particle between two literals.
    Random {
        /// The lowest value.
        min: Value,
        /// The highest value.
        max: Value,
    },
}

fn one() -> f32 {
    1.0
}

/// A typed literal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Value {
    /// A number.
    F32(f32),
    /// Two numbers.
    Float2([f32; 2]),
    /// Three numbers.
    Float3([f32; 3]),
    /// Four numbers.
    Float4([f32; 4]),
    /// An unsigned integer.
    U32(u32),
    /// A signed integer.
    I32(i32),
}

impl Value {
    /// The attribute type of this value.
    pub fn ty(&self) -> AttrType {
        match self {
            Self::F32(_) => AttrType::F32,
            Self::Float2(_) => AttrType::Float2,
            Self::Float3(_) => AttrType::Float3,
            Self::Float4(_) => AttrType::Float4,
            Self::U32(_) => AttrType::U32,
            Self::I32(_) => AttrType::I32,
        }
    }
}

/// The type of a particle attribute or parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum AttrType {
    /// A number.
    F32,
    /// Two numbers.
    Float2,
    /// Three numbers.
    Float3,
    /// Four numbers.
    Float4,
    /// An unsigned integer.
    U32,
    /// A signed integer.
    I32,
}

/// Plays a `.vfx.ron` effect at the entity. Simulation data: hashed and saved like any component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Effects")]
#[serde(deny_unknown_fields)]
pub struct VfxEffect {
    /// The `.vfx.ron` effect.
    pub effect: AssetRef,
    /// Spawning (default true); turning it back on restarts the effect.
    #[serde(default = "yes")]
    pub playing: bool,
    /// Overrides of the effect's parameters, by name.
    #[serde(default)]
    pub params: BTreeMap<String, ParamValue>,
    /// A fixed random seed (none: derived from the session seed and the entity).
    #[serde(default)]
    pub seed: Option<u64>,
    /// What happens while it is off screen.
    #[serde(default)]
    pub cull: EffectCull,
    /// What happens when a finite effect has finished (M21 21.40: Niagara's completion and
    /// `bAutoDestroy`, Godot's `one_shot` turning `emitting` off).
    #[serde(default, skip_serializing_if = "EffectFinish::is_keep")]
    pub finish: EffectFinish,
    /// Runs the effect's warmup when it starts, so it begins mid-play (default true; Niagara's
    /// Warmup Time, Godot's `preprocess`; M21 21.47).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub prewarm: bool,
}

fn yes() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

impl VfxEffect {
    /// Effect `effect`, playing, with no overrides (Niagara's `SpawnSystemAtLocation`).
    pub fn new(effect: AssetRef) -> Self {
        Self {
            effect,
            playing: true,
            params: BTreeMap::new(),
            seed: None,
            cull: EffectCull::default(),
            finish: EffectFinish::default(),
            prewarm: true,
        }
    }

    /// This effect with parameter `name` set to `value` (`SetVariableFloat` and its kin).
    pub fn with_param(mut self, name: impl Into<String>, value: Value) -> Self {
        self.params.insert(name.into(), ParamValue::Lit(value));
        self
    }

    /// This effect doing `finish` when it has finished.
    pub fn with_finish(mut self, finish: EffectFinish) -> Self {
        self.finish = finish;
        self
    }

    /// This effect with its warmup run on start (`true`, the default) or not.
    pub fn with_prewarm(mut self, prewarm: bool) -> Self {
        self.prewarm = prewarm;
        self
    }
}

/// What an effect does while none of it is visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Effects")]
pub enum EffectCull {
    /// Keep simulating (not drawn).
    #[default]
    Simulate,
    /// Pause until it is visible again.
    PauseWhenHidden,
}

/// What a finite effect does once every particle is dead (its duration after it started).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Effects")]
pub enum EffectFinish {
    /// Nothing: `playing` stays on (an endless effect never finishes).
    #[default]
    Keep,
    /// `playing` turns off (Niagara's deactivation on completion, Godot's `one_shot`).
    Stop,
    /// The entity and its descendants are despawned (Niagara's `bAutoDestroy`).
    Despawn,
}

impl EffectFinish {
    /// Whether it is the default.
    pub fn is_keep(&self) -> bool {
        *self == Self::Keep
    }
}

/// A signal: spawn `count` particles at once from emitter `emitter` of the target's `VfxEffect`.
/// Raised on tick t, it spawns on the particle update of tick t + 1 (ignored while stopped).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(rpc(multicast, unreliable), category = "Effects", default)]
#[serde(default, deny_unknown_fields)]
pub struct VfxBurst {
    /// The emitter's name in the effect.
    pub emitter: String,
    /// Particles to spawn.
    pub count: u32,
}

/// A signal: restart the target's `VfxEffect` from its beginning, turning it on if it was off
/// (M21 21.40: Niagara's `Activate(true)` / `ResetSystem`, Godot's `restart()`). Raised on tick t,
/// it restarts the effect on tick t + 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(rpc(multicast), category = "Effects")]
pub struct VfxReset;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effect_without_a_finish_reads_and_writes_as_before() {
        let text = r#"{"effect":"builtin:texture/white","playing":true,"params":{},"seed":null,"cull":"Simulate"}"#;
        let effect: VfxEffect = serde_json::from_str(text).unwrap();
        assert_eq!(effect.finish, EffectFinish::Keep);
        assert_eq!(serde_json::to_string(&effect).unwrap(), text);
        let stop = effect.with_finish(EffectFinish::Stop);
        assert!(
            serde_json::to_string(&stop)
                .unwrap()
                .contains(r#""finish":"Stop""#)
        );
    }
}
