//! Cursor-over events on physics objects (M21 21.91, ADR-0526): Unreal's player controller with
//! `bEnableMouseOverEvents` traces under the cursor and raises `OnBeginCursorOver` /
//! `OnEndCursorOver` on the primitive it hits; Godot's `CollisionObject3D` `mouse_entered` /
//! `mouse_exited` with the viewport's physics picking. The physics step fills them.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The longest cursor trace, in metres (Unreal's `HitResultTraceDistance`).
pub const MAX_CURSOR_DISTANCE: f32 = 1_000_000.0;

/// On an entity with a `ScreenView` (the player's view): every physics step traces the pointer
/// ray and raises [`CursorOver`] on the nearest object it newly hits and [`CursorOut`] on the one
/// it left. Unreal's `bEnableMouseOverEvents`; Godot's `physics_object_picking`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct CursorOverEvents {
    /// Physics layers the trace sees, bit `n` for layer `n` (Unreal's click trace channel;
    /// Godot picks any object with a collision layer).
    pub layers: u16,
    /// Sensors (areas) are picked too (Godot picks `Area3D`s; default true).
    pub sensors: bool,
    /// The longest trace, in metres (Unreal's `HitResultTraceDistance`, 100000 cm by default).
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub max_distance: f32,
    /// The object under the cursor now (written by the physics step).
    pub over: Option<EntityId>,
}

impl Default for CursorOverEvents {
    fn default() -> Self {
        Self {
            layers: u16::MAX,
            sensors: true,
            max_distance: 1000.0,
            over: None,
        }
    }
}

impl CursorOverEvents {
    /// The trace length in metres: `max_distance` clamped to (0, [`MAX_CURSOR_DISTANCE`]]; `None`
    /// when it isn't a positive number.
    pub fn trace_length(&self) -> Option<f32> {
        (self.max_distance.is_finite() && self.max_distance > 0.0)
            .then(|| self.max_distance.min(MAX_CURSOR_DISTANCE))
    }

    /// Records `now` as the object under the cursor; returns (left, entered) when it changed.
    pub fn update(
        &mut self,
        now: Option<EntityId>,
    ) -> Option<(Option<EntityId>, Option<EntityId>)> {
        if self.over == now {
            return None;
        }
        let left = std::mem::replace(&mut self.over, now);
        Some((left, now))
    }
}

/// On a physics object: the cursor trace passes through it to what is behind (M21 21.95; Godot's
/// `input_ray_pickable = false`, Unreal's primitive ignoring the cursor's trace channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(deny_unknown_fields)]
pub struct NotPickable {}

/// Signal: the cursor began pointing at this object (Unreal's `OnBeginCursorOver`; Godot's
/// `mouse_entered`). Delivered the tick after the step that saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Physics")]
#[serde(deny_unknown_fields)]
pub struct CursorOver {
    /// The view entity whose cursor it is.
    pub view: EntityId,
}

/// Signal: the cursor stopped pointing at this object (Unreal's `OnEndCursorOver`; Godot's
/// `mouse_exited`). Delivered the tick after the step that saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Physics")]
#[serde(deny_unknown_fields)]
pub struct CursorOut {
    /// The view entity whose cursor it is.
    pub view: EntityId,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_reports_only_changes() {
        use concordia_core::id::{DeterministicIdGen, IdSource};
        let mut source = DeterministicIdGen::new(7);
        let (a, b) = (source.next_id().unwrap(), source.next_id().unwrap());
        let mut c = CursorOverEvents::default();
        assert_eq!(c.update(None), None);
        assert_eq!(c.update(Some(a)), Some((None, Some(a))));
        assert_eq!(c.update(Some(a)), None);
        assert_eq!(c.update(Some(b)), Some((Some(a), Some(b))));
        assert_eq!(c.update(None), Some((Some(b), None)));
        assert_eq!(c.trace_length(), Some(1000.0));
        c.max_distance = f32::NAN;
        assert_eq!(c.trace_length(), None);
    }
}
