//! Sounds from gameplay, the Unreal way (M21 21.38, ADR-0453): `PlaySound2D`,
//! `PlaySoundAtLocation` and `SpawnSoundAttached` spawn an entity with the engine's
//! `AudioEmitter` (Unreal's `UAudioComponent`) and `AudioPlayback`, and return its id at once (a
//! reserved spawn id), so the module keeps the handle; stopping, playing again and sound-class
//! volumes are signals and patches. The simulation follows each sound from its length
//! (`AudioPlayback`: playing, position, `AudioFinished`); what reaches the speakers is
//! presentation. A sound is an imported sound or a cue (`asset:…`). Each play takes a
//! [`SoundVoice`] (M21 21.60): a volume in decibels (a plain `f32`), or with a pitch multiplier
//! and a bus override (Unreal's `PitchMultiplier` and Sound Class).

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_script_protocol::audio::{
    AudioEmitter, AudioPlayback, BusEffectSet, SetBusEffect, SetBusGain, SetBusMute, SetCuePitch,
    SoundVoice, StopCue, check_gain_db,
};
use concordia_script_protocol::{AssetRef, Target};

use super::{RunCtx, value};
use crate::scene::{Parent, Transform};

impl RunCtx<'_> {
    /// Plays `sound` once, unpositioned, and forgets it when it ends (Unreal's `PlaySound2D`,
    /// Godot's `AudioStreamPlayer.play` on a new player); returns the sound's entity.
    pub fn play_sound_2d(
        &mut self,
        sound: &AssetRef,
        voice: impl Into<SoundVoice>,
    ) -> Result<EntityId, String> {
        let emitter = emitter(sound, voice)?;
        let components = vec![value(&emitter)?, value(&AudioPlayback::auto_destroy())?];
        Ok(self.spawn_actor(components))
    }

    /// Plays `sound` once at `at` and forgets it when it ends (Unreal's `PlaySoundAtLocation`,
    /// Godot's `AudioStreamPlayer3D` at a point); returns the sound's entity.
    pub fn play_sound_at_location(
        &mut self,
        sound: &AssetRef,
        at: Vec3,
        voice: impl Into<SoundVoice>,
    ) -> Result<EntityId, String> {
        if !at.is_finite() {
            return Err(format!("a sound's location must be finite, got {at:?}"));
        }
        let emitter = emitter(sound, voice)?;
        let place = Transform {
            translation: at,
            ..Transform::default()
        };
        let components = vec![
            value(&emitter)?,
            value(&AudioPlayback::auto_destroy())?,
            value(&place)?,
        ];
        Ok(self.spawn_actor(components))
    }

    /// Plays `sound` on a new child of `parent` that follows it, and returns the child (Unreal's
    /// `SpawnSoundAttached` returning its audio component): it stays after the sound ends, so the
    /// module can play it again, stop it and read its `AudioPlayback`; despawn it when done.
    pub fn spawn_sound_attached(
        &mut self,
        sound: &AssetRef,
        parent: EntityId,
        voice: impl Into<SoundVoice>,
    ) -> Result<EntityId, String> {
        let emitter = emitter(sound, voice)?;
        let components = vec![
            value(&emitter)?,
            value(&AudioPlayback::default())?,
            value(&Transform::default())?,
            value(&Parent(parent))?,
        ];
        Ok(self.spawn_actor(components))
    }

    /// Plays `sound` once more on `entity` (Godot's `play()` on an existing player; it restarts
    /// what the entity's `AudioPlayback` follows).
    pub fn play_sound_on(
        &mut self,
        entity: impl Into<Target>,
        sound: &AssetRef,
        voice: impl Into<SoundVoice>,
    ) -> Result<(), String> {
        let voice = voice.into();
        voice.check()?;
        self.signal(entity, &voice.play(sound.clone()))
    }

    /// Stops what `entity` plays: its emitter (`playing` false) and anything `PlayCue` started
    /// on it (Unreal's `UAudioComponent::Stop`, Godot's `stop`).
    pub fn stop_sound(&mut self, entity: impl Into<Target>) -> Result<(), String> {
        let target = entity.into();
        self.patch(
            target,
            "AudioEmitter",
            &serde_json::json!({"playing": false}),
        )?;
        self.signal(target, &StopCue::default())
    }

    /// Retunes what `play_sound_on` started on `entity` while it plays to pitch multiplier
    /// `pitch` (M21 21.62; Unreal's `UAudioComponent::SetPitchMultiplier`, Godot's `pitch_scale`
    /// on a playing player). An emitter's own sound follows a patch of `AudioEmitter.pitch`.
    pub fn set_sound_pitch(&mut self, entity: impl Into<Target>, pitch: f32) -> Result<(), String> {
        self.signal(entity, &SetCuePitch::all(pitch)?)
    }

    /// Sets bus `bus`'s volume (Unreal's sound class volume through `SetSoundMixClassOverride`,
    /// Godot's `AudioServer.set_bus_volume_db`), carried by `context` (any entity, Unreal's world
    /// context object); applied the next tick.
    pub fn set_bus_volume_db(
        &mut self,
        context: impl Into<Target>,
        bus: &str,
        gain_db: f32,
    ) -> Result<(), String> {
        check_gain_db(gain_db)?;
        let set = SetBusGain {
            bus: bus.to_owned(),
            gain_db,
        };
        self.signal(context, &set)
    }

    /// Mutes or unmutes bus `bus`, keeping its volume (Godot's `AudioServer.set_bus_mute`).
    pub fn set_bus_mute(
        &mut self,
        context: impl Into<Target>,
        bus: &str,
        mute: bool,
    ) -> Result<(), String> {
        let set = SetBusMute {
            bus: bus.to_owned(),
            mute,
        };
        self.signal(context, &set)
    }

    /// Changes one slot of bus `bus`'s effect chain (M21 21.48; Unreal's submix effect chain and
    /// presets, Godot's `AudioServer.add_bus_effect`/`set_bus_effect_enabled`/
    /// `remove_bus_effect`): put an effect (a parameter change when the slot holds the same
    /// kind), bypass it, or remove it; applied the next tick.
    pub fn set_bus_effect(
        &mut self,
        context: impl Into<Target>,
        bus: &str,
        set: BusEffectSet,
    ) -> Result<(), String> {
        set.check()?;
        let set = SetBusEffect {
            bus: bus.to_owned(),
            set,
        };
        self.signal(context, &set)
    }
}

/// An emitter playing `sound` with `voice`, checked.
fn emitter(sound: &AssetRef, voice: impl Into<SoundVoice>) -> Result<AudioEmitter, String> {
    let voice = voice.into();
    voice.check()?;
    Ok(voice.emitter(sound.clone()))
}
