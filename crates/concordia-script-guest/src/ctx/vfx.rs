//! Particle effects from scripts (M21 21.40, ADR-0455), the Niagara way: spawn a Sparx effect at a
//! place (`SpawnSystemAtLocation`) or under an entity (`SpawnSystemAttached`), set its user
//! parameters (`SetVariableFloat` / `Vec3` / `LinearColor`), turn it on and off (`Activate` /
//! `Deactivate`), restart it (`ResetSystem`), burst it, and read whether it is alive
//! (`IsActive`: `VfxEffect.playing`, which a finished effect with `EffectFinish::Stop` turns off).
//! Edits apply at the end of the phase like every command.

use concordia_script_protocol::Target;
use concordia_script_protocol::vfx::{Value, VfxBurst, VfxEffect, VfxReset};
use serde_json::json;

use super::{RunCtx, value};
use crate::scene::Transform;

/// The effect component's registered name.
const EFFECT: &str = "VfxEffect";

impl RunCtx<'_> {
    /// Spawns `effect` at `at` (world space; Niagara's `SpawnSystemAtLocation`); its target.
    pub fn spawn_effect(&mut self, effect: &VfxEffect, at: Transform) -> Result<Target, String> {
        Ok(self.spawn(vec![value(&at)?, value(effect)?]))
    }

    /// Spawns `effect` under `parent` at `offset` (local; `SpawnSystemAttached`), so it follows
    /// the parent and is despawned with its tree.
    pub fn spawn_effect_attached(
        &mut self,
        effect: &VfxEffect,
        parent: impl Into<Target>,
        offset: Transform,
    ) -> Result<Target, String> {
        let target = self.spawn_effect(effect, offset)?;
        self.set_parent(target, parent);
        Ok(target)
    }

    /// Sets user parameter `name` of `target`'s effect to `value` (`SetVariableFloat` and its
    /// kin; a colour is a linear `Float4`).
    pub fn set_effect_parameter(
        &mut self,
        target: impl Into<Target>,
        name: &str,
        value: Value,
    ) -> Result<(), String> {
        if name.is_empty() {
            return Err("an effect parameter needs a name".to_owned());
        }
        let target = target.into();
        let lit = serde_json::to_value(value).map_err(|e| e.to_string())?;
        // A merge patch merges objects, so the old override goes first (it may be of another kind).
        self.patch(target, EFFECT, &json!({ "params": { name: null } }))?;
        self.patch(
            target,
            EFFECT,
            &json!({ "params": { name: { "Lit": lit } } }),
        )
    }

    /// Turns `target`'s effect on (`Activate`; turning a stopped effect on starts it again) or
    /// off (`Deactivate`: live particles finish their lives).
    pub fn set_effect_active(&mut self, target: impl Into<Target>, on: bool) -> Result<(), String> {
        self.patch(target, EFFECT, &json!({ "playing": on }))
    }

    /// Restarts `target`'s effect from its beginning next tick, turning it on (`ResetSystem`,
    /// Godot's `restart()`).
    pub fn restart_effect(&mut self, target: impl Into<Target>) -> Result<(), String> {
        self.signal(target, &VfxReset)
    }

    /// Spawns `count` particles from emitter `emitter` of `target`'s effect next tick.
    pub fn burst_effect(
        &mut self,
        target: impl Into<Target>,
        emitter: &str,
        count: u32,
    ) -> Result<(), String> {
        self.signal(
            target,
            &VfxBurst {
                emitter: emitter.to_owned(),
                count,
            },
        )
    }
}
