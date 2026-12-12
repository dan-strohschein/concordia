//! Tweens (M21 21.30): Godot's `create_tween` and its controls. A [`TweenBuilder`] lays the
//! tweeners out on a timeline; `play_tween` sends it to the owning entity as a
//! [`TweenControl`] signal, so it starts next tick in `anim.tween` and dies with its owner.
//! Calls come back as `TweenStep`, `TweenCallback` and `TweenFinished` signals; `Timelines`
//! (declare `.reads::<Timelines>()`) answers `is_valid` and `is_running`.

use concordia_script_protocol::Target;
use concordia_script_protocol::tween::{TweenBuilder, TweenControl, TweenOp};

use super::RunCtx;

impl RunCtx<'_> {
    /// A new tween whose handle no other tween of this tick shares (Godot's `create_tween`).
    pub fn create_tween(&mut self) -> TweenBuilder {
        self.tweens += 1;
        TweenBuilder::new(tween_id(self.tick.seed, self.tweens))
    }

    /// Starts `tween` on `owner` next tick (Godot's `bind_node`: it dies with `owner`); its
    /// handle, or the tween's first bad argument.
    pub fn play_tween(
        &mut self,
        owner: impl Into<Target>,
        tween: &TweenBuilder,
    ) -> Result<u64, String> {
        let timeline = tween.build()?;
        let id = timeline.id;
        self.control_tween(owner, id, TweenOp::Start(timeline))?;
        Ok(id)
    }

    /// Sends `op` to timeline `id` on `owner` (applied next tick; unknown ids are ignored).
    pub fn control_tween(
        &mut self,
        owner: impl Into<Target>,
        id: u64,
        op: TweenOp,
    ) -> Result<(), String> {
        self.signal(owner, &TweenControl { timeline: id, op })
    }

    /// Removes timeline `id` from `owner` (Godot's `Tween.kill`).
    pub fn kill_tween(&mut self, owner: impl Into<Target>, id: u64) -> Result<(), String> {
        self.control_tween(owner, id, TweenOp::Kill)
    }
}

/// A non-zero handle from the run's seed and the n-th create (SplitMix64's finalizer).
fn tween_id(seed: u64, n: u32) -> u64 {
    let mut z = seed.wrapping_add(u64::from(n).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)).max(1)
}
