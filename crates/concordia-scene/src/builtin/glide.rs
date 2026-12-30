//! Places between two known ones (M22 22.3c): what a client shows between two snapshots, and where a
//! server's rewound query finds a body between two ticks. Both use this, so they agree.

use super::Transform;

/// Metres per second above which something was put at its next place, not moved there.
pub const TELEPORT_SPEED: f32 = 100.0;

impl Transform {
    /// `share` of the way to `to` (past 1 it goes on in the same direction, keeping `to`'s scale);
    /// the rotation takes the shorter arc.
    pub fn toward(&self, to: &Self, share: f32) -> Self {
        Self {
            translation: self.translation.lerp(to.translation, share),
            rotation: self.rotation.slerp(to.rotation, share).normalize(),
            scale: self.scale.lerp(to.scale, share.min(1.0)),
        }
    }

    /// Whether getting to `to` in `seconds` would be faster than [`TELEPORT_SPEED`].
    pub fn jumps_to(&self, to: &Self, seconds: f32) -> bool {
        self.translation.distance(to.translation) > TELEPORT_SPEED * seconds
    }
}
