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

/// The lowest and highest pitch multiplier a play may set (M21 21.60; Unreal's
/// `PitchMultiplier`, Godot's `pitch_scale`); the mixer's playback-rate limit is the top.
pub const PITCH_RANGE: std::ops::RangeInclusive<f32> = 0.01..=16.0;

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
    /// Pitch multiplier on the cue's drawn pitch, in [0.01, 16] (M21 21.60; Unreal's
    /// `PitchMultiplier`, Godot's `pitch_scale`); it changes duration too.
    #[serde(default = "unit", skip_serializing_if = "is_unit")]
    #[reflect(range(min = 0.01, max = 16.0))]
    pub pitch: f32,
    /// The bus it plays on instead of the cue's (M21 21.60; Unreal's Sound Class override,
    /// Godot's `bus`); none: the cue's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
}

fn yes() -> bool {
    true
}

fn unit() -> f32 {
    1.0
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's `skip_serializing_if` passes a reference
fn is_unit(v: &f32) -> bool {
    *v == 1.0
}

/// Checks a play's pitch multiplier and bus override (M21 21.60).
pub fn check_voice(pitch: f32, bus: Option<&str>) -> Result<(), String> {
    if !(pitch.is_finite() && PITCH_RANGE.contains(&pitch)) {
        return Err(format!(
            "a pitch multiplier must be in [{}, {}], got {pitch}",
            PITCH_RANGE.start(),
            PITCH_RANGE.end()
        ));
    }
    if bus.is_some_and(|b| b.trim().is_empty()) {
        return Err("a bus override must name a bus".into());
    }
    Ok(())
}

impl AudioEmitter {
    /// An emitter playing `cue` now at its own volume.
    pub fn playing(cue: AssetRef) -> Self {
        Self {
            cue,
            playing: true,
            volume_db: 0.0,
            pitch: 1.0,
            bus: None,
        }
    }
}

/// How one play sounds (M21 21.60): extra volume, a pitch multiplier and a bus override. Unreal's
/// `PlaySound2D`/`PlaySoundAtLocation` volume and pitch multipliers and Sound Class; Godot's
/// player `volume_db`, `pitch_scale` and `bus`. A plain `f32` is a volume in decibels.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundVoice {
    /// Extra volume in decibels, in [−80, 24].
    pub volume_db: f32,
    /// Pitch multiplier, in [0.01, 16].
    pub pitch: f32,
    /// The bus instead of the cue's (none: the cue's).
    pub bus: Option<String>,
}

impl Default for SoundVoice {
    fn default() -> Self {
        Self {
            volume_db: 0.0,
            pitch: 1.0,
            bus: None,
        }
    }
}

impl From<f32> for SoundVoice {
    fn from(volume_db: f32) -> Self {
        Self {
            volume_db,
            ..Self::default()
        }
    }
}

/// A bare float literal (`play_sound_2d(&s, -3.0)`) falls back to `f64`.
impl From<f64> for SoundVoice {
    fn from(volume_db: f64) -> Self {
        Self::from(volume_db as f32)
    }
}

impl SoundVoice {
    /// The same voice at pitch multiplier `pitch`.
    #[must_use]
    pub fn pitch(mut self, pitch: f32) -> Self {
        self.pitch = pitch;
        self
    }

    /// The same voice on bus `bus`.
    #[must_use]
    pub fn bus(mut self, bus: impl Into<String>) -> Self {
        self.bus = Some(bus.into());
        self
    }

    /// Refuses a volume, pitch or bus out of range.
    pub fn check(&self) -> Result<(), String> {
        check_gain_db(self.volume_db).map_err(|_| {
            format!(
                "a sound's volume must be in [-80, 24] dB, got {}",
                self.volume_db
            )
        })?;
        check_voice(self.pitch, self.bus.as_deref())
    }

    /// An emitter playing `cue` with this voice.
    pub fn emitter(&self, cue: AssetRef) -> AudioEmitter {
        AudioEmitter {
            volume_db: self.volume_db,
            pitch: self.pitch,
            bus: self.bus.clone(),
            ..AudioEmitter::playing(cue)
        }
    }

    /// A `PlayCue` playing `cue` once with this voice.
    pub fn play(&self, cue: AssetRef) -> PlayCue {
        PlayCue {
            cue,
            volume_db: self.volume_db,
            pitch: self.pitch,
            bus: self.bus.clone(),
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
    /// Pitch multiplier on the cue's drawn pitch, in [0.01, 16] (M21 21.60; Unreal's
    /// `PlaySound2D` `PitchMultiplier`, Godot's `pitch_scale`).
    #[serde(default = "unit", skip_serializing_if = "is_unit")]
    #[reflect(range(min = 0.01, max = 16.0))]
    pub pitch: f32,
    /// The bus it plays on instead of the cue's (M21 21.60; Unreal's Sound Class override,
    /// Godot's `bus`); none: the cue's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
}

impl PlayCue {
    /// Plays `cue` once at its own volume, pitch and bus.
    pub fn new(cue: AssetRef) -> Self {
        Self {
            cue,
            volume_db: 0.0,
            pitch: 1.0,
            bus: None,
        }
    }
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

/// A signal: retune what `PlayCue` started on the target entity while it plays (that cue only,
/// or everything) to pitch multiplier `pitch`, in [0.01, 16] (M21 21.62; Unreal's
/// `UAudioComponent::SetPitchMultiplier` on a fire-and-forget sound, Godot's `pitch_scale` on a
/// playing player). An emitter's own sound follows `AudioEmitter.pitch` instead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(multicast), category = "Audio")]
#[serde(deny_unknown_fields)]
pub struct SetCuePitch {
    /// Only this cue (none: all of them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<AssetRef>,
    /// The pitch multiplier on each voice's drawn pitch.
    #[reflect(range(min = 0.01, max = 16.0))]
    pub pitch: f32,
}

impl SetCuePitch {
    /// Retunes everything the entity's `PlayCue`s started, checking `pitch`.
    pub fn all(pitch: f32) -> Result<Self, String> {
        check_voice(pitch, None)?;
        Ok(Self { cue: None, pitch })
    }

    /// Whether it retunes `cue`.
    pub fn hits(&self, cue: &AssetRef) -> bool {
        self.cue.as_ref().is_none_or(|c| c == cue)
    }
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

/// Effect slots on one bus (M21 21.48; Unreal's submix effect chain, Godot's bus effects).
pub const MAX_BUS_EFFECTS: usize = 8;

/// One effect on a bus's chain (M21 21.48): Unreal's submix effect presets (`Submix Effect
/// Filter`: low pass and high pass with a cutoff and Q) and source pitch shifter; Godot's
/// `AudioEffectLowPassFilter`, `AudioEffectHighPassFilter` and `AudioEffectPitchShift`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum BusEffect {
    /// A 12 dB/octave low-pass filter (RBJ biquad).
    LowPass {
        /// Cutoff in hertz, in [10, 20000].
        cutoff_hz: f32,
        /// Resonance Q, in [0.1, 20] (0.7071 is flat, Butterworth).
        q: f32,
    },
    /// A 12 dB/octave high-pass filter (RBJ biquad).
    HighPass {
        /// Cutoff in hertz, in [10, 20000].
        cutoff_hz: f32,
        /// Resonance Q, in [0.1, 20] (0.7071 is flat, Butterworth).
        q: f32,
    },
    /// Shifts pitch, keeping time, by a ratio in [0.01, 16] (2 is an octave up).
    PitchShift {
        /// The pitch ratio.
        pitch_scale: f32,
    },
}

impl BusEffect {
    /// Refuses parameters outside their ranges.
    pub fn check(&self) -> Result<(), String> {
        let within =
            |name: &str, v: f32, lo: f32, hi: f32| match v.is_finite() && (lo..=hi).contains(&v) {
                true => Ok(()),
                false => Err(format!("{name} {v} must be in [{lo}, {hi}]")),
            };
        match *self {
            Self::LowPass { cutoff_hz, q } | Self::HighPass { cutoff_hz, q } => {
                within("cutoff_hz", cutoff_hz, 10.0, 20_000.0)?;
                within("q", q, 0.1, 20.0)
            }
            Self::PitchShift { pitch_scale } => within("pitch_scale", pitch_scale, 0.01, 16.0),
        }
    }

    /// Whether `other` is the same kind of effect (its state carries over a parameter change).
    pub fn same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// An effect in a bus's chain and whether it is bypassed (Unreal's submix chain entry with
/// `bBypass`; Godot's `set_bus_effect_enabled(.., false)`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct BusEffectDef {
    /// The effect.
    pub effect: BusEffect,
    /// Passes the sound through unchanged, keeping the effect's state.
    #[serde(default)]
    pub bypass: bool,
}

/// A change to one slot of a bus's effect chain: put `effect` there (keeping its state when
/// the kind is the same: a parameter change), set `bypass`, or `remove` it.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct BusEffectSet {
    /// The slot, in [0, 8).
    pub slot: u32,
    /// The effect to put in the slot.
    pub effect: Option<BusEffect>,
    /// Bypass the slot's effect (none keeps it; a new effect starts active).
    pub bypass: Option<bool>,
    /// Empties the slot.
    pub remove: bool,
}

impl BusEffectSet {
    /// Refuses a slot out of range, bad parameters, or a change that does nothing.
    pub fn check(&self) -> Result<(), String> {
        if self.slot as usize >= MAX_BUS_EFFECTS {
            return Err(format!(
                "slot {} must be below {MAX_BUS_EFFECTS}",
                self.slot
            ));
        }
        if let Some(effect) = &self.effect {
            effect.check()?;
        }
        match (self.remove, self.effect.is_some() || self.bypass.is_some()) {
            (true, true) => Err("remove takes no effect or bypass".into()),
            (false, false) => Err("set an effect, a bypass, or remove".into()),
            _ => Ok(()),
        }
    }
}

/// A signal: change one slot of bus `bus`'s effect chain from gameplay (M21 21.48; Unreal's
/// `AddSubmixEffect`/`RemoveSubmixEffect`/`SetSubmixEffectChainOverride` and preset settings,
/// Godot's `AudioServer.add_bus_effect`/`remove_bus_effect`/`set_bus_effect_enabled` and effect
/// properties); applied the tick it is delivered and kept until the engine closes. A bad change
/// is warned about once and ignored. Any entity may carry it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Audio", default)]
#[serde(default, deny_unknown_fields)]
pub struct SetBusEffect {
    /// The bus.
    pub bus: String,
    /// The change.
    pub set: BusEffectSet,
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
    /// The tick it started (or its pitch last changed, M21 21.61; `played` counts before it).
    pub started_tick: u64,
    /// Seconds into the sound (Godot's `get_playback_position`).
    pub position: f32,
    /// A one-shot that played to its end.
    pub finished: bool,
    /// The playing sound's own length in seconds (0 when unknown: it ends at once).
    pub length: f32,
    /// The playing sound's playback-rate ratio (its drawn pitch times the multiplier).
    pub pitch: f32,
    /// The emitter's pitch multiplier `pitch` includes (M21 21.61; 0 reads as 1).
    pub multiplier: f32,
    /// Seconds of the sound played before `started_tick`'s rate began (M21 21.61: a live pitch
    /// change restarts the count from there).
    pub played: f32,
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

    #[test]
    fn a_voice_checks_its_volume_pitch_and_bus() {
        assert_eq!(
            SoundVoice::from(-6.0),
            SoundVoice {
                volume_db: -6.0,
                pitch: 1.0,
                bus: None
            }
        );
        assert!(
            SoundVoice::from(0.0)
                .pitch(0.01)
                .bus("Music")
                .check()
                .is_ok()
        );
        assert!(SoundVoice::from(0.0).pitch(16.0).check().is_ok());
        for bad in [0.0, -1.0, 0.009, 16.5, f32::NAN, f32::INFINITY] {
            let e = SoundVoice::default().pitch(bad).check().unwrap_err();
            assert!(e.contains("pitch multiplier"), "{bad}: {e}");
        }
        assert!(
            SoundVoice::default()
                .bus(" ")
                .check()
                .unwrap_err()
                .contains("bus")
        );
        assert!(
            SoundVoice::from(30.0)
                .check()
                .unwrap_err()
                .contains("volume")
        );
    }

    #[test]
    fn a_float_literal_is_a_volume() {
        fn voice(v: impl Into<SoundVoice>) -> SoundVoice {
            v.into()
        }
        assert_eq!(voice(-3.0), SoundVoice::from(-3.0f32));
        assert_eq!(voice(0.0).pitch, 1.0);
    }

    #[test]
    fn a_voice_builds_its_emitter_and_play() {
        let cue: AssetRef = "builtin:sound/beep".parse().unwrap();
        let voice = SoundVoice::from(-3.0).pitch(1.5).bus("Music");
        let emitter = voice.emitter(cue.clone());
        assert!(emitter.playing);
        assert_eq!((emitter.volume_db, emitter.pitch), (-3.0, 1.5));
        assert_eq!(emitter.bus.as_deref(), Some("Music"));
        let play = voice.play(cue.clone());
        assert_eq!((play.cue, play.volume_db, play.pitch), (cue, -3.0, 1.5));
        assert_eq!(play.bus.as_deref(), Some("Music"));
    }

    #[test]
    fn pitch_and_bus_default_and_stay_out_of_the_text() {
        let emitter: AudioEmitter =
            serde_json::from_str(r#"{"cue": "builtin:sound/beep"}"#).unwrap();
        assert_eq!((emitter.pitch, emitter.bus.as_deref()), (1.0, None));
        let text = serde_json::to_string(&emitter).unwrap();
        assert!(!text.contains("pitch") && !text.contains("bus"), "{text}");
        let play: PlayCue = serde_json::from_str(r#"{"cue": "builtin:sound/beep"}"#).unwrap();
        assert_eq!(play, PlayCue::new("builtin:sound/beep".parse().unwrap()));
        let pitched: PlayCue =
            serde_json::from_str(r#"{"cue": "builtin:sound/beep", "pitch": 0.5, "bus": "UI"}"#)
                .unwrap();
        assert_eq!((pitched.pitch, pitched.bus.as_deref()), (0.5, Some("UI")));
    }
}
