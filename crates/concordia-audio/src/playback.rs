//! `audio.playback` (M21 21.38, ADR-0453): the simulation's view of what each entity with
//! `AudioPlayback` plays, kept at `FrameEnd` from the simulation clock and the sound's length, so
//! gameplay reads `playing`, the position and `AudioFinished` deterministically (Unreal's
//! `IsPlaying`/`OnAudioFinished`, Godot's `playing`/`get_playback_position`/`finished`) while the
//! mixer stays presentation. A start draws the cue's sound and pitch with the key `audio.collect`
//! uses (the entity, the tick and which play of the tick), so both pick the same sound.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_terra::{Phase, Schedule, SystemCtx, View, processor};

use crate::collect::fold;
use crate::components::{
    AudioEmitter, AudioFinished, AudioPlayback, PlayCue, SetCuePitch, StopCue,
};
use crate::core::{AudioShared, voice_pitch};
use crate::cue::DrawKey;
use crate::library::AudioLibrary;

/// The processor's name.
pub const PLAYBACK: &str = "audio.playback";

/// What one entity's tick brings: its emitter, and the plays and stops delivered to it.
#[derive(Default)]
struct Inputs {
    emitter: Option<AudioEmitter>,
    plays: Vec<PlayCue>,
    stops: Vec<StopCue>,
    pitches: Vec<SetCuePitch>,
}

/// What a tracked sound is: its length in its own seconds, its pitch and whether it loops.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    length: f64,
    pitch: f64,
    looping: bool,
}

/// One entity's playback this tick, and what it raises.
struct Step {
    id: EntityId,
    playback: AudioPlayback,
    finished: Option<AssetRef>,
}

/// Adds `audio.playback` to `FrameEnd` (every play session, whatever the output).
pub(crate) fn add_playback(schedule: &mut Schedule, shared: AudioShared, rate: NonZeroU32) {
    let step = 1.0 / f64::from(rate.get());
    schedule.add_processor(
        processor(PLAYBACK, Phase::FrameEnd)
            .reads::<AudioEmitter>()
            .writes::<AudioPlayback>()
            .receives::<PlayCue>()
            .receives::<StopCue>()
            .receives::<SetCuePitch>()
            .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| {
                run(view, &shared, ctx.tick.0, step);
            }),
    );
}

/// Updates every `AudioPlayback`, then raises `AudioFinished` and despawns auto-destroyed ones.
fn run(view: &mut View<'_>, shared: &AudioShared, tick: u64, step: f64) {
    let tracked = gather(view);
    if tracked.is_empty() {
        return;
    }
    let core = shared.lock();
    let steps: Vec<Step> = tracked
        .into_iter()
        .map(|(id, (playback, inputs))| advance(id, playback, inputs, core.library(), tick, step))
        .collect();
    drop(core);
    let written: BTreeMap<EntityId, AudioPlayback> =
        steps.iter().map(|s| (s.id, s.playback.clone())).collect();
    let ids: Vec<EntityId> = written.keys().copied().collect();
    if let Ok(query) = view.query::<&mut AudioPlayback>() {
        query.for_each_of(&ids, |id, p| {
            if let Some(new) = written.get(&id) {
                *p = new.clone();
            }
        });
    }
    let Ok(commands) = view.commands() else {
        return;
    };
    for s in steps {
        let Some(cue) = s.finished else { continue };
        commands.signal(s.id, AudioFinished { cue });
        if s.playback.auto_destroy {
            commands.despawn(s.id);
        }
    }
}

/// Every `AudioPlayback` with its emitter and delivered signals, by entity.
fn gather(view: &mut View<'_>) -> BTreeMap<EntityId, (AudioPlayback, Inputs)> {
    let mut tracked: BTreeMap<EntityId, (AudioPlayback, Inputs)> = BTreeMap::new();
    if let Ok(query) = view.query::<&AudioPlayback>() {
        query.for_each(|id, p| {
            tracked.insert(id, (p.clone(), Inputs::default()));
        });
    }
    if tracked.is_empty() {
        return tracked;
    }
    if let Ok(query) = view.query::<&AudioEmitter>() {
        query.for_each(|id, e| {
            if let Some((_, inputs)) = tracked.get_mut(&id) {
                inputs.emitter = Some(e.clone());
            }
        });
    }
    for (id, play) in view.signals::<PlayCue>().unwrap_or_default() {
        if let Some((_, inputs)) = tracked.get_mut(id) {
            inputs.plays.push(play.clone());
        }
    }
    for (id, stop) in view.signals::<StopCue>().unwrap_or_default() {
        if let Some((_, inputs)) = tracked.get_mut(id) {
            inputs.stops.push(stop.clone());
        }
    }
    for (id, set) in view.signals::<SetCuePitch>().unwrap_or_default() {
        if let Some((_, inputs)) = tracked.get_mut(id) {
            inputs.pitches.push(set.clone());
        }
    }
    tracked
}

/// One entity's tick, in `audio.collect`'s order: the emitter (stop or start), stops, then
/// plays; then the position, and the end of a one-shot.
fn advance(
    id: EntityId,
    mut playback: AudioPlayback,
    inputs: Inputs,
    library: &AudioLibrary,
    tick: u64,
    step: f64,
) -> Step {
    let mut n = 0;
    if let Some(emitter) = &inputs.emitter {
        let was = playback.emitting.clone();
        playback.emitting = emitter.playing.then(|| emitter.cue.clone());
        if was.is_some() && was != playback.emitting && playback.cue == was {
            clear(&mut playback);
        }
        if emitter.playing && was.as_ref() == Some(&emitter.cue) && playback.cue == was {
            retune(&mut playback, emitter.pitch, tick, step);
        }
        if emitter.playing && was.as_ref() != Some(&emitter.cue) {
            start(
                &mut playback,
                id,
                (&emitter.cue, emitter.pitch),
                library,
                (tick, n),
            );
            n += 1;
        }
    }
    for stop in &inputs.stops {
        if stop.cue.is_none() || stop.cue == playback.cue {
            clear(&mut playback);
        }
    }
    for set in &inputs.pitches {
        if playback.cue.as_ref().is_some_and(|c| set.hits(c)) {
            retune(&mut playback, set.pitch, tick, step);
        }
    }
    for play in &inputs.plays {
        start(
            &mut playback,
            id,
            (&play.cue, play.pitch),
            library,
            (tick, n),
        );
        n += 1;
    }
    let finished = position(&mut playback, tick, step);
    Step {
        id,
        playback,
        finished,
    }
}

/// Starts tracking `cue` played at pitch multiplier `multiplier`, drawn as the `n`-th play of
/// `tick` on `id`.
fn start(
    playback: &mut AudioPlayback,
    id: EntityId,
    (cue, multiplier): (&AssetRef, f32),
    library: &AudioLibrary,
    (tick, n): (u64, u32),
) {
    let shape = shape(library, cue, id, tick, n);
    playback.cue = Some(cue.clone());
    playback.started_tick = tick;
    playback.position = 0.0;
    playback.finished = false;
    playback.length = shape.map_or(0.0, |s| s.length as f32);
    playback.pitch = voice_pitch(shape.map_or(1.0, |s| s.pitch as f32), multiplier);
    playback.multiplier = multiplier;
    playback.played = 0.0;
    playback.looping = shape.is_some_and(|s| s.looping);
}

/// Follows a live pitch change on the playing emitter (M21 21.61): what played so far is kept
/// and the count restarts at `tick` at the new rate.
fn retune(playback: &mut AudioPlayback, multiplier: f32, tick: u64, step: f64) {
    let old = match playback.multiplier > 0.0 {
        true => playback.multiplier,
        false => 1.0,
    };
    if !playback.is_playing() || old == multiplier {
        return;
    }
    let drawn = playback.pitch / voice_pitch(1.0, old);
    playback.played = played(playback, tick, step) as f32;
    playback.started_tick = tick;
    playback.pitch = voice_pitch(drawn, multiplier);
    playback.multiplier = multiplier;
}

/// Seconds of the sound played by `tick`.
fn played(playback: &AudioPlayback, tick: u64, step: f64) -> f64 {
    f64::from(playback.played)
        + tick.saturating_sub(playback.started_tick) as f64 * step * f64::from(playback.pitch)
}

/// Stops tracking.
fn clear(playback: &mut AudioPlayback) {
    playback.cue = None;
    playback.position = 0.0;
    playback.played = 0.0;
    playback.finished = false;
}

/// Moves the position to `tick`; returns the cue when a one-shot just ended.
fn position(playback: &mut AudioPlayback, tick: u64, step: f64) -> Option<AssetRef> {
    if !playback.is_playing() {
        return None;
    }
    let length = f64::from(playback.length);
    let played = played(playback, tick, step);
    if playback.looping && length > 0.0 {
        playback.position = (played % length) as f32;
        return None;
    }
    if played < length {
        playback.position = played as f32;
        return None;
    }
    playback.position = playback.length;
    playback.finished = true;
    playback.cue.clone()
}

/// The drawn sound's length and the drawn pitch (none if the cue or its sound isn't loaded).
fn shape(library: &AudioLibrary, cue: &AssetRef, id: EntityId, tick: u64, n: u32) -> Option<Shape> {
    let loaded = library.cue(cue)?;
    let draw = loaded.draw(DrawKey {
        entity: fold(id),
        tick,
        n,
    });
    let entry = loaded
        .sounds
        .get(draw.sound.min(loaded.sounds.len().checked_sub(1)?))?;
    let (frames, rate) = library.sound(&entry.sound)?.frames_and_rate()?;
    Some(Shape {
        length: frames as f64 / f64::from(rate),
        pitch: f64::from(draw.pitch),
        looping: loaded.looping,
    })
}
