# ADR-0495: Per-play pitch and bus on engine sounds
- Status: Proposed (M21 21.60, 2026-12-16)
- Date: 2026-12-16
- Builds on: ADR-0453 (sounds from gameplay scripts, `AudioPlayback`), ADR-0066 (cues, buses, the mixer)

## Context
21.38 made every imported `.wav`/`.ogg` playable from scripts (`play_sound_2d`, `play_sound_at_location`, `spawn_sound_attached`, `play_sound_on`). A bare sound plays as a one-sound cue on Master at pitch 1 (`AudioLibrary::ensure_sound_cue`). A cue file can name a bus and a pitch range, but a script that decides each voice at run time can't. The reference port's sound bank decides every voice's stream, volume, pitch and bus in gameplay (PORTING.md gap 25's remainder; about 60 call sites). So each voice plays on Master at its file's pitch.

Unreal gives each play a pitch multiplier (`PlaySound2D`/`PlaySoundAtLocation` `PitchMultiplier`, `UAudioComponent::SetPitchMultiplier`) and routes by Sound Class (a Sound Class override on the component or the play). Godot's players have `pitch_scale` and `bus`.

## Decision
1. **`AudioEmitter` and `PlayCue` gain `pitch` and `bus`.**
   - `pitch` is a multiplier on the cue's drawn pitch, in [0.01, 16] (`PITCH_RANGE`, the mixer's limit at the top). It defaults to 1.
   - `bus` names the bus the play uses instead of the cue's. It defaults to none, which keeps the cue's bus.
   - Both fields are left out of the text when they hold their defaults, so existing scenes, prefabs and hashes are unchanged.
2. **The voice's playback rate is the drawn pitch times the multiplier, clamped to the mixer's (0, 16]** (`voice_pitch`). It changes the duration, as in Unreal and Godot. `AudioPlayback.pitch` and `position` follow the same product, so a script's `get_playback_position` and `finished` stay true to what is heard.
3. **An unknown bus is the cue's existing failure:** the play is skipped and warned about once per message, as a cue naming a missing bus already is.
4. **Scripts pass a `SoundVoice`** (`volume_db`, `pitch`, `bus`, built with `SoundVoice::from(volume_db).pitch(p).bus(name)`) to the four `play_sound*`/`spawn_sound_attached` calls. `From<f32>` keeps every existing call, which passes a volume in decibels, as it is. The voice is checked in the guest before anything is raised.
5. **The Godot API map marks `AudioStreamPlayer(3D).pitch_scale` and `.bus` Mapped** onto the new fields. Scene-placed players already import both into their generated cue (unchanged).

## Consequences
- Every engine sound can be played at the pitch and on the bus gameplay decides, with no `.cue.ron` per variation.
- No interchange, WIT or codec change. The fields travel as component and signal values.
- Open:
  - The multiplier applies when a play starts. Changing `AudioEmitter.pitch` while it sounds takes effect at the next play. Unreal's live `SetPitchMultiplier` would need a mixer pitch command, and `AudioPlayback` would need to integrate position across the change.
  - A bus override doesn't move a voice that is already playing.

## References
Epic's public docs: `UGameplayStatics::PlaySound2D`, `PlaySoundAtLocation` and `SpawnSoundAttached` (Volume and Pitch Multiplier), `UAudioComponent::SetPitchMultiplier`, Sound Classes and Sound Class overrides. Godot's class reference: `AudioStreamPlayer`/`AudioStreamPlayer3D` `pitch_scale` and `bus`. No engine source was read.
