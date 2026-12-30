//! One entity's recent places from snapshots, and where it is shown between them.

use std::collections::VecDeque;

use concordia_core::id::EntityId;
use concordia_core::math::Mat4;
use concordia_scene::builtin::{Transform, world_transform};
use concordia_terra::World;

/// The most snapshots kept for one entity.
const MAX_SAMPLES: usize = 256;

/// The moment shown, in server ticks.
#[derive(Debug, Clone, Copy)]
pub(super) struct View {
    pub(super) at: f64,
    /// The newest tick heard of.
    pub(super) newest: f64,
    /// The interpolation delay.
    pub(super) delay: f64,
    /// How far past an entity's newest place it may go on.
    pub(super) ahead: f64,
}

/// How an entity's shown place came about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shown {
    /// Between two snapshots, or before the first.
    Between,
    /// Past the newest snapshot, going on as it moved.
    Extrapolated,
    /// Past the newest snapshot by more than allowed: standing still.
    Held,
    /// The server's newest value; nothing more is known to come.
    AtRest,
}

/// A place at a server tick.
#[derive(Debug, Clone, Copy)]
struct Sample {
    at: f64,
    value: Transform,
    /// It was put there, not moved there.
    jump: bool,
}

/// One entity's places, oldest first; never empty.
#[derive(Debug)]
pub(super) struct Track {
    entity: EntityId,
    /// Whom its places are relative to.
    parent: Option<EntityId>,
    samples: VecDeque<Sample>,
    shown: Transform,
}

impl Track {
    /// A track that starts at `value` on tick `at`.
    pub(super) fn new(
        entity: EntityId,
        parent: Option<EntityId>,
        at: f64,
        value: Transform,
    ) -> Self {
        let first = Sample {
            at,
            value,
            jump: false,
        };
        Self {
            entity,
            parent,
            samples: VecDeque::from([first]),
            shown: value,
        }
    }

    pub(super) fn entity(&self) -> EntityId {
        self.entity
    }

    pub(super) fn parent(&self) -> Option<EntityId> {
        self.parent
    }

    /// Where it is shown.
    pub(super) fn shown(&self) -> &Transform {
        &self.shown
    }

    /// Adds its place at tick `at`. Snapshots up to tick `still_until` said nothing new, so a long
    /// way since then was a teleport.
    pub(super) fn push(&mut self, at: f64, value: Transform, still_until: f64, dt: f64) {
        let Some(last) = self.samples.back().copied() else {
            return;
        };
        if at <= last.at {
            return;
        }
        let ticks = (at - still_until.max(last.at)).max(1.0);
        let jump = last.value.jumps_to(&value, (ticks * dt) as f32);
        self.samples.push_back(Sample { at, value, jump });
        if self.samples.len() > MAX_SAMPLES {
            self.samples.pop_front();
        }
    }

    /// Its places are relative to `parent` from now on: it goes on from where it is shown in the
    /// world at moment `now`.
    pub(super) fn reparent(&mut self, world: &World, parent: Option<EntityId>, now: f64) {
        let carried = carried(world, &self.shown, self.parent, parent);
        self.parent = parent;
        if let Some(value) = carried {
            self.samples.clear();
            self.samples.push_back(Sample {
                at: now,
                value,
                jump: false,
            });
            self.shown = value;
        } else {
            self.restart(parent);
        }
    }

    /// Forgets all but its newest place, which is relative to `parent`.
    pub(super) fn restart(&mut self, parent: Option<EntityId>) {
        self.parent = parent;
        let old = self.samples.len().saturating_sub(1);
        self.samples.drain(..old);
        if let Some(last) = self.samples.back_mut() {
            last.jump = false;
            self.shown = last.value;
        }
    }

    /// Moves it to where it was at `view`, forgetting places no longer needed.
    pub(super) fn show(&mut self, view: &View) -> Shown {
        while self.samples.get(1).is_some_and(|next| next.at <= view.at)
            && (self.samples.len() > 2 || view.newest > self.samples[1].at)
        {
            self.samples.pop_front();
        }
        let first = self.samples[0];
        let Some(next) = self.samples.get(1).copied() else {
            self.shown = first.value;
            return match view.at >= first.at {
                true => Shown::AtRest,
                false => Shown::Between,
            };
        };
        // Something that stood still sets off just before its first new place, not since it stopped.
        let from = first.at.max(next.at - view.delay.max(1.0));
        let share = |at: f64| ((at - from) / (next.at - from)).max(0.0) as f32;
        let (value, shown) = if view.at < next.at {
            let value = match next.jump {
                true => first.value,
                false => first.value.toward(&next.value, share(view.at)),
            };
            (value, Shown::Between)
        } else if view.at == next.at || next.jump {
            (next.value, Shown::Between)
        } else {
            let most = next.at + view.ahead;
            let value = first.value.toward(&next.value, share(view.at.min(most)));
            let past = view.at > most;
            (
                value,
                if past {
                    Shown::Held
                } else {
                    Shown::Extrapolated
                },
            )
        };
        self.shown = value;
        shown
    }
}

/// `local` under `old`, as a place under `new`; `None` when a parent is gone or has no inverse.
fn carried(
    world: &World,
    local: &Transform,
    old: Option<EntityId>,
    new: Option<EntityId>,
) -> Option<Transform> {
    let base = |parent: Option<EntityId>| match parent {
        Some(p) => world_transform(world, p),
        None => Some(Mat4::IDENTITY),
    };
    let local =
        Mat4::from_scale_rotation_translation(local.scale, local.rotation, local.translation);
    let (scale, rotation, translation) =
        (base(new)?.inverse() * base(old)? * local).to_scale_rotation_translation();
    let finite = scale.is_finite() && rotation.is_finite() && translation.is_finite();
    finite.then(|| Transform {
        translation,
        rotation: rotation.normalize(),
        scale,
    })
}

#[cfg(test)]
mod tests {
    use concordia_core::id::{DeterministicIdGen, IdSource};
    use concordia_core::math::{Quat, Vec3};

    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn at(x: f32) -> Transform {
        Transform {
            translation: Vec3::new(x, 0.0, 0.0),
            ..Transform::default()
        }
    }

    fn view(at: f64, newest: f64) -> View {
        View {
            at,
            newest,
            delay: 6.0,
            ahead: 6.0,
        }
    }

    fn id() -> EntityId {
        DeterministicIdGen::new(1).next_id().unwrap()
    }

    fn track(x: f32) -> Track {
        Track::new(id(), None, 10.0, at(x))
    }

    #[test]
    fn it_goes_on_past_the_newest_snapshot_for_a_while_then_holds() {
        let mut t = track(0.0);
        t.push(11.0, at(0.1), 10.0, DT);
        assert_eq!(t.show(&view(13.0, 11.0)), Shown::Extrapolated);
        assert!((t.shown().translation.x - 0.3).abs() < 1e-5);
        assert_eq!(t.show(&view(30.0, 11.0)), Shown::Held);
        assert!((t.shown().translation.x - 0.7).abs() < 1e-5, "{t:?}");
        // The next snapshot shows it had stopped.
        assert_eq!(t.show(&view(31.0, 25.0)), Shown::AtRest);
        assert_eq!(*t.shown(), at(0.1));
    }

    #[test]
    fn a_long_rest_is_no_slow_motion() {
        let mut t = track(0.0);
        t.push(100.0, at(0.1), 99.0, DT);
        t.show(&view(93.0, 100.0));
        assert_eq!(*t.shown(), at(0.0));
        t.show(&view(97.0, 100.0));
        assert!((t.shown().translation.x - 0.05).abs() < 1e-5, "{t:?}");
    }

    #[test]
    fn a_teleport_is_one_step() {
        let mut t = track(0.0);
        t.push(100.0, at(5.0), 99.0, DT);
        t.show(&view(99.9, 100.0));
        assert_eq!(*t.shown(), at(0.0));
        t.show(&view(100.5, 100.0));
        assert_eq!(*t.shown(), at(5.0));
    }

    #[test]
    fn a_turn_takes_the_shorter_way() {
        let turned = |degrees: f32| Transform {
            rotation: Quat::from_rotation_y(degrees.to_radians()),
            ..Transform::default()
        };
        let mut t = Track::new(id(), None, 10.0, turned(170.0));
        t.push(12.0, turned(-170.0), 11.0, DT);
        t.show(&view(11.0, 12.0));
        let angle = t.shown().rotation.angle_between(turned(180.0).rotation);
        assert!(angle < 1e-3, "{angle}");
    }
}
