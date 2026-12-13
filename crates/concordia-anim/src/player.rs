//! `AnimPlayer`: plays one clip on a skinned entity at the fixed step. The component lives in the
//! script protocol (M21 21.39) so scripts use the engine's own type.

pub use concordia_script_protocol::anim::AnimPlayer;

/// The playback position after moving `delta` seconds through a clip of `duration`: wrapped
/// when looping, else clamped to the clip; 0 for an empty clip or a non-finite result.
pub fn advance(time: f32, delta: f32, duration: f32, looping: bool) -> f32 {
    let t = time + delta;
    if duration.is_nan() || duration <= 0.0 || !t.is_finite() {
        return 0.0;
    }
    if looping {
        t.rem_euclid(duration)
    } else {
        t.clamp(0.0, duration)
    }
}

/// Whether a step from `time` by `delta` through a clip of `duration` that doesn't loop reaches
/// its end (the far end for a backward step) on this step.
pub fn reaches_end(time: f32, delta: f32, duration: f32) -> bool {
    if !(duration > 0.0 && delta.is_finite() && time.is_finite()) || delta == 0.0 {
        return false;
    }
    match delta > 0.0 {
        true => time < duration && time + delta >= duration,
        false => time > 0.0 && time + delta <= 0.0,
    }
}
