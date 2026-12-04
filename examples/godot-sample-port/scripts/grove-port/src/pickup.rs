//! `res://scripts/pickup.gd`: a collectable gem that bobs and spins; the player's overlap adds to
//! the score and deactivates it. The area's `body_entered` is its `ContactBegan`; the `Gem`
//! child's `position.y` and `rotation.y` are a [`Pose`] on it; `hide()` removes the gem mesh's
//! `MeshRenderer`; `_sound.play()` is a [`Play`] to the `Sound` emitter.

use core::num::NonZeroU32;

use concordia_reflect::Reflect;
use concordia_script_guest::math::sin;
use concordia_script_guest::{EntityId, RunCtx};
use serde::{Deserialize, Serialize};

use crate::engine::{ContactBegan, MeshRenderer};
use crate::game_state::AddScore;
use crate::godot::{deg_to_rad, physics_ticks_per_second, wrapf};
use crate::pose::Pose;
use crate::sound::Play;

/// GDScript class `Pickup` (res://scripts/pickup.gd:1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "grove.Pickup", default)]
pub struct Pickup {
    /// `@export var score_value: int = 1` (res://scripts/pickup.gd:6).
    pub score_value: i64,
    /// `@export var bob_height: float = 0.15` (res://scripts/pickup.gd:7).
    pub bob_height: f64,
    /// `@export var bob_hz: float = 0.5` (res://scripts/pickup.gd:8).
    pub bob_hz: f64,
    /// `@export var spin_degrees_per_second: float = 90.0` (res://scripts/pickup.gd:9).
    pub spin_degrees_per_second: f64,
    /// `@export var loot: LootTable` (res://scripts/pickup.gd:10): unused by the script.
    pub loot: Option<String>,
    /// `var active: bool = true` (res://scripts/pickup.gd:12).
    pub active: bool,
    /// `var _tick: int = 0` (res://scripts/pickup.gd:13).
    pub tick: i64,
    /// The gem's `rotation.y` in radians.
    pub yaw: f64,
    /// `$Gem` (res://scripts/pickup.gd:15).
    pub gem: Option<EntityId>,
    /// `$Gem`'s mesh, hidden on collection.
    pub gem_mesh: Option<EntityId>,
    /// `$Sound` (res://scripts/pickup.gd:16).
    pub sound: Option<EntityId>,
    /// The `GameState` autoload.
    pub game_state: Option<EntityId>,
}

impl Default for Pickup {
    fn default() -> Self {
        Self {
            score_value: 1,
            bob_height: 0.15,
            bob_hz: 0.5,
            spin_degrees_per_second: 90.0,
            loot: None,
            active: true,
            tick: 0,
            yaw: 0.0,
            gem: None,
            gem_mesh: None,
            sound: None,
            game_state: None,
        }
    }
}

/// Signal `collected` (res://scripts/pickup.gd:4), on the pickup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "grove.Collected", default)]
pub struct Collected {
    /// The points it gave.
    pub score_value: i64,
}

/// One effect of a collection, in `_on_body_entered`'s order (res://scripts/pickup.gd:32).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    /// `GameState.add_score(score_value)`.
    AddScore(AddScore),
    /// `_gem.hide()`.
    HideGem,
    /// `_sound.play()`.
    PlaySound(Play),
    /// `collected.emit()`.
    Collected(Collected),
}

impl Pickup {
    /// GDScript `func _physics_process` (res://scripts/pickup.gd:23) at Godot's integer
    /// `Engine.physics_ticks_per_second`: the gem's bob height, or `None` once inactive.
    pub fn physics_process(&mut self, ticks_per_second: NonZeroU32) -> Option<f64> {
        if !self.active {
            return None;
        }
        self.tick += 1;
        let t = self.tick as f64 / f64::from(ticks_per_second.get());
        let pi = core::f64::consts::PI;
        self.yaw = wrapf(deg_to_rad(self.spin_degrees_per_second) * t, -pi, pi);
        Some(self.bob_height * sin(core::f64::consts::TAU * self.bob_hz * t))
    }

    /// GDScript `func _on_body_entered` (res://scripts/pickup.gd:32): the collection's effects,
    /// none when already collected.
    pub fn on_body_entered(&mut self) -> Vec<Effect> {
        if !self.active {
            return Vec::new();
        }
        self.active = false;
        vec![
            Effect::AddScore(AddScore {
                amount: self.score_value,
            }),
            Effect::HideGem,
            Effect::PlaySound(Play { from_start: true }),
            Effect::Collected(Collected {
                score_value: self.score_value,
            }),
        ]
    }
}

/// `grove.pickup`: collects on a contact delivered to the pickup, else bobs and spins the gem
/// (a [`Pose`] that `grove.pose` applies before the physics step).
pub(crate) fn run(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let contacts = ctx.signals::<ContactBegan>()?;
    let hz = physics_ticks_per_second(ctx.dt())
        .ok_or_else(|| format!("a tick of {} s has no whole tick rate", ctx.dt()))?;
    let ids = ctx.ids().to_vec();
    let mut pickups: Vec<Pickup> = ctx.read()?;
    for (id, pickup) in ids.into_iter().zip(&mut pickups) {
        if contacts.iter().any(|(target, _)| *target == id) {
            let effects = pickup.on_body_entered();
            carry_out(ctx, id, pickup, &effects)?;
        }
        if let Some(bob) = pickup.physics_process(hz)
            && let Some(gem) = pickup.gem
        {
            let pose = Pose {
                y: Some(bob),
                yaw: Some(pickup.yaw),
            };
            ctx.insert(gem, &pose)?;
        }
    }
    ctx.write(&pickups)
}

/// The collection's effects on the entities they name; one whose entity isn't bound is skipped.
fn carry_out(
    ctx: &mut RunCtx<'_>,
    id: EntityId,
    pickup: &Pickup,
    effects: &[Effect],
) -> Result<(), String> {
    for effect in effects {
        match effect {
            Effect::AddScore(add) => {
                if let Some(state) = pickup.game_state {
                    ctx.signal(state, add)?;
                }
            }
            Effect::HideGem => {
                if let Some(mesh) = pickup.gem_mesh {
                    ctx.remove::<MeshRenderer>(mesh);
                }
            }
            Effect::PlaySound(play) => {
                if let Some(sound) = pickup.sound {
                    ctx.signal(sound, play)?;
                }
            }
            Effect::Collected(collected) => ctx.signal(id, collected)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collecting_scores_hides_the_gem_and_plays_its_sound_once() {
        let mut pickup = Pickup {
            score_value: 3,
            ..Pickup::default()
        };
        assert_eq!(
            pickup.on_body_entered(),
            [
                Effect::AddScore(AddScore { amount: 3 }),
                Effect::HideGem,
                Effect::PlaySound(Play { from_start: true }),
                Effect::Collected(Collected { score_value: 3 }),
            ]
        );
        assert!(pickup.on_body_entered().is_empty(), "collected once");
    }
}
