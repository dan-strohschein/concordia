//! `MoveSpeed` (M7): feeds how fast a character moves over the ground to its animation graph, so
//! one that is steered (by a crowd, a path, physics or a script) walks when it walks and stands
//! when it stands, without a script. Unreal's animation blueprints read their pawn's ground speed
//! for the same purpose.

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::{Phase, Schedule, SystemCtx, View, processor};
use serde::{Deserialize, Serialize};

use crate::graph_player::AnimGraphPlayer;
use crate::processors::{CHUNK, POSE, SAMPLE};

/// `anim.move_speed`: writes each `MoveSpeed` into its entity's graph player.
pub const MOVE_SPEED: &str = "anim.move_speed";

/// Writes how fast this entity moves over the ground into a number of its animation graph: 0
/// standing, 1 at `full` or faster.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation", default)]
#[serde(default, deny_unknown_fields)]
pub struct MoveSpeed {
    /// The graph's number to write.
    pub parameter: String,
    /// The speed that writes 1, in meters per second (more than 0).
    pub full: f32,
    /// How long a change of speed takes to show, in seconds (0: at once).
    pub settle: f32,
    /// Where the entity was when last read (the engine's; leave it out).
    pub last: Option<Vec3>,
}

impl Default for MoveSpeed {
    fn default() -> Self {
        Self {
            parameter: "walk_amount".to_owned(),
            full: 1.5,
            settle: 0.15,
            last: None,
        }
    }
}

impl MoveSpeed {
    /// The graph's number after the entity reached `at`, `dt` seconds after it was last read, from
    /// the number `now`. Height doesn't count, and no time changes nothing.
    fn step(&mut self, at: Vec3, dt: f32, now: f32) -> f32 {
        let Some(last) = self.last.filter(|_| dt > 0.0) else {
            self.last.get_or_insert(at);
            return now;
        };
        self.last = Some(at);
        let speed = (at - last).with_y(0.0).length() / dt;
        let share = (speed / self.full.max(f32::EPSILON)).clamp(0.0, 1.0);
        // A plain fraction, not an exponential: the same bits on every platform.
        now + (share - now) * (dt / (dt + self.settle.max(0.0)))
    }
}

/// Adds `anim.move_speed` to `FrameEnd`, before graphs are evaluated; a far character's speed is
/// read when its pose is due, over the whole time since.
pub(crate) fn add_move_speed(schedule: &mut Schedule) {
    schedule.add_processor(
        processor(MOVE_SPEED, Phase::FrameEnd)
            .writes::<MoveSpeed>()
            .writes::<AnimGraphPlayer>()
            .reads::<Transform>()
            .lod()
            .after(POSE)
            .before(SAMPLE)
            .run(|view: &mut View<'_>, ctx: &SystemCtx<'_>| {
                let Ok(query) = view.query::<(&mut MoveSpeed, &mut AnimGraphPlayer, &Transform)>()
                else {
                    return;
                };
                query.par_for_each_deferred_due(
                    ctx.jobs,
                    CHUNK,
                    |_, _, due, (moving, player, at)| {
                        let now = player.floats.get(&moving.parameter).copied().unwrap_or(0.0);
                        let next = moving.step(at.translation, due.dt, now);
                        match player.floats.get_mut(&moving.parameter) {
                            Some(value) => *value = next,
                            None => {
                                player.floats.insert(moving.parameter.clone(), next);
                            }
                        }
                    },
                );
            }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_once() -> MoveSpeed {
        MoveSpeed {
            settle: 0.0,
            full: 2.0,
            ..MoveSpeed::default()
        }
    }

    #[test]
    fn the_share_of_full_speed_over_the_ground_is_written() {
        let mut m = at_once();
        assert_eq!(
            m.step(Vec3::ZERO, 0.5, 0.0),
            0.0,
            "the first read has no speed"
        );
        assert_eq!(
            m.step(Vec3::new(0.5, 3.0, 0.0), 0.5, 0.0),
            0.5,
            "1 of 2 m/s; height is left out"
        );
        assert_eq!(
            m.step(Vec3::new(9.5, 3.0, 0.0), 0.5, 0.5),
            1.0,
            "a jump is a full walk, no more"
        );
        assert_eq!(m.step(Vec3::new(9.5, 3.0, 0.0), 0.5, 1.0), 0.0, "standing");
    }

    #[test]
    fn paused_time_changes_nothing() {
        let mut m = at_once();
        m.step(Vec3::ZERO, 0.5, 0.0);
        assert_eq!(m.step(Vec3::X, 0.0, 0.25), 0.25);
        assert_eq!(
            m.last,
            Some(Vec3::ZERO),
            "the way moved counts once time runs again"
        );
    }

    #[test]
    fn a_change_settles() {
        let mut m = MoveSpeed {
            settle: 0.3,
            full: 1.0,
            ..MoveSpeed::default()
        };
        m.step(Vec3::ZERO, 0.1, 0.0);
        let first = m.step(Vec3::X * 0.1, 0.1, 0.0);
        assert!((first - 0.25).abs() < 1e-5, "0.1 of 0.4 s: {first}");
    }

    #[test]
    fn a_full_speed_of_zero_is_a_walk_whenever_it_moves() {
        let mut m = at_once();
        m.full = 0.0;
        m.step(Vec3::ZERO, 0.5, 0.0);
        assert_eq!(m.step(Vec3::X, 0.5, 0.0), 1.0);
        assert_eq!(m.step(Vec3::X, 0.5, 1.0), 0.0);
    }
}
