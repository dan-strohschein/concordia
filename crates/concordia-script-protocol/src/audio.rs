//! Gameplay's audio requests and playback state (ADR-0066), moved from `concordia-audio` (M21
//! 21.38, ADR-0453) so gameplay scripts play, stop and follow sounds with the engine's own types
//! (Unreal's `UAudioComponent`, `PlaySound2D`, `SpawnSoundAttached`; Godot's
//! `AudioStreamPlayer`). `concordia-audio` re-exports every item and keeps the mixer. These are
//! hashed simulation state; voices live outside the world.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::reference::AssetRef;

/// The quietest and loudest gain a request may set, in decibels.
pub const GAIN_DB_RANGE: std::ops::RangeInclusive<f32> = -80.0..=24.0;

/// Plays a cue (or a sound, played as a one-sound cue) while `playing` is true: a looping cue
/// loops; a one-shot cue plays once each time `playing` turns true. Positioned at the entity's
/// `Transform` when the cue is spatial. Unreal's `UAudioComponent`, Godot's `AudioStreamPlayer`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Audio")]
#[serde(deny_unknown_fields)]
pub struct AudioEmitter {
    /// The `.cue.ron` cue, or an imported sound.
    pub cue: AssetRef,
    /// Sounding (default true).
    #[serde(default = "yes")]
    pub playing: bool,
    /// Extra volume in decibels, in [−80, 24].
    #[serde(default)]
    #[reflect(range(min = -80.0, max = 24.0))]
    pub volume_db: f32,
}

fn yes() -> bool {
    true
}

impl AudioEmitter {
    /// An emitter playing `cue` now at its own volume.
    pub fn playing(cue: AssetRef) -> Self {
        Self {
            cue,
            playing: true,
            volume_db: 0.0,
        }
    }
}

/// Where sound is heard from: the lowest-id entity with one (its `Transform`: right +x,
/// forward −z). Put it on the camera or the player.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Audio", default)]
#[serde(default, deny_unknown_fields)]
pub struct AudioListener {
    /// Scales every positioned sound's gain (default 1).
    #[reflect(range(min = 0.0, max = 16.0))]
    pub gain: f32,
}

impl Default for AudioListener {
    fn default() -> Self {
        Self { gain: 1.0 }
    }
}

/// Animation clip events that sound: event name → cue, played at the entity (2.4.4's
/// `AnimEvent`). Events with no entry are ignored.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Audio", default)]
#[serde(default, deny_unknown_fields)]
pub struct AnimEventCues {
    /// Event name → cue.
    pub cues: BTreeMap<String, AssetRef>,
}

/// A signal: play a cue (or a sound) once at the target entity (unpositioned if it has no
/// `Transform`). Raised on tick t, it sounds on tick t + 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(multicast, unreliable), category = "Audio")]
#[serde(deny_unknown_fields)]
pub struct PlayCue {
    /// The cue.
    pub cue: AssetRef,
    /// Extra volume in decibels.
    #[serde(default)]
    pub volume_db: f32,
}

/// A signal: stop what the target entity started (that cue only, or everything), with the
/// 5 ms ramp.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(rpc(multicast), category = "Audio", default)]
#[serde(default, deny_unknown_fields)]
pub struct StopCue {
    /// Only this cue (none: all of them).
    pub cue: Option<AssetRef>,
}

/// A signal: set bus `bus`'s gain to `gain_db` (in [−80, 24]) from gameplay, as `audio.buses`
/// does; applied the tick it is delivered and kept until the engine closes. An unknown bus or a
/// gain out of range is warned about once and ignored. Unreal's sound class volume
/// (`SetSoundMixClassOverride`), Godot's `AudioServer.set_bus_volume_db`. Any entity may carry
/// it (Unreal's world context object).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Audio", default)]
#[serde(default, deny_unknown_fields)]
pub struct SetBusGain {
    /// The bus.
    pub bus: String,
    /// The gain in decibels.
    pub gain_db: f32,
}

/// A signal: mute or unmute bus `bus` from gameplay (M21 21.38; Godot's
/// `AudioServer.set_bus_mute`, Unreal's sound class volume to 0), keeping its gain; applied the
/// tick it is delivered and kept until the engine closes. Any entity may carry it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Audio", default)]
#[serde(default, deny_unknown_fields)]
pub struct SetBusMute {
    /// The bus.
    pub bus: String,
    /// Muted.
    pub mute: bool,
}

/// Follows what the entity's emitter or `PlayCue` started last (M21 21.38): Unreal's
/// `UAudioComponent::IsPlaying`, `OnAudioFinished` and `bAutoDestroy`; Godot's `playing`,
/// `get_playback_position` and `finished`. The `audio.playback` processor keeps it from the
/// simulation clock and the sound's length (deterministic, whatever the output does), at the end
/// of each tick: `position` counts real (undilated) seconds times the pitch from the tick the
/// sound started, wrapping for looping cues; a one-shot sets `finished`, raises
/// [`AudioFinished`] and, with `auto_destroy`, despawns the entity. Stopping (`playing` false or
/// `StopCue`) clears it without `AudioFinished`, as Godot's `stop` does.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Audio", default)]
#[serde(default, deny_unknown_fields)]
pub struct AudioPlayback {
    /// Despawn the entity when its sound finishes (Unreal's `bAutoDestroy`).
    pub auto_destroy: bool,
    /// What plays (none: nothing).
    pub cue: Option<AssetRef>,
    /// The tick it started.
    pub started_tick: u64,
    /// Seconds into the sound (Godot's `get_playback_position`).
    pub position: f32,
    /// A one-shot that played to its end.
    pub finished: bool,
    /// The playing sound's own length in seconds (0 when unknown: it ends at once).
    pub length: f32,
    /// The playing sound's drawn playback-rate ratio.
    pub pitch: f32,
    /// The playing cue loops (`position` wraps; it never finishes).
    pub looping: bool,
    /// The entity's emitter's cue while it was last seen playing (how a start is noticed).
    pub emitting: Option<AssetRef>,
}

impl AudioPlayback {
    /// Tracks the entity's sound, despawning it when the sound finishes.
    pub fn auto_destroy() -> Self {
        Self {
            auto_destroy: true,
            ..Self::default()
        }
    }

    /// Whether a sound is playing now (Unreal's `IsPlaying`, Godot's `playing`).
    pub fn is_playing(&self) -> bool {
        self.cue.is_some() && !self.finished
    }
}

/// Signal: the entity's one-shot sound played to its end (Unreal's `OnAudioFinished`, Godot's
/// `finished`); raised by `audio.playback` on an entity with [`AudioPlayback`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Audio")]
#[serde(deny_unknown_fields)]
pub struct AudioFinished {
    /// The cue (or sound) that finished.
    pub cue: AssetRef,
}

/// Checks a bus gain request (finite, in [−80, 24] dB).
pub fn check_gain_db(gain_db: f32) -> Result<(), String> {
    match gain_db.is_finite() && GAIN_DB_RANGE.contains(&gain_db) {
        true => Ok(()),
        false => Err(format!("a bus gain must be in [-80, 24] dB, got {gain_db}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_is_playing_until_finished() {
        let mut p = AudioPlayback::auto_destroy();
        assert!(!p.is_playing() && p.auto_destroy);
        p.cue = Some("builtin:sound/beep".parse().unwrap());
        assert!(p.is_playing());
        p.finished = true;
        assert!(!p.is_playing());
    }

    #[test]
    fn gains_are_checked() {
        assert!(check_gain_db(-6.0).is_ok());
        assert!(check_gain_db(-81.0).is_err());
        assert!(check_gain_db(f32::NAN).is_err());
    }
}
