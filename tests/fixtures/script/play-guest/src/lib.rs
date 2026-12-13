//! The play guest module (`play`, M21 21.38): gameplay events and sounds, the Unreal way.
//! - `play.zone` (on each `play.Zone`, an area) logs the `OverlapBegan`/`OverlapEnded` signals
//!   delivered to it (`OnComponentBeginOverlap`/`OnComponentEndOverlap`, Godot's `body_entered`,
//!   `area_entered`, ...).
//! - `play.armory` (on each `play.Armory`) spawns a `play.Weapon` on its first run with
//!   `spawn_actor` (Unreal's `SpawnActor` returning the actor), parents it, tags it by its id in
//!   the same run and stores the id in the armory's own component in that run.
//! - `play.jukebox` (on each `play.Jukebox`) on its first run spawns a sound attached to itself
//!   (`SpawnSoundAttached`, kept), a 2D one-shot (`PlaySound2D`) and one at a location
//!   (`PlaySoundAtLocation`), sets the SFX bus to -6 dB and mutes Music; every run it records
//!   the kept sound's `AudioPlayback` (playing, position) and the ticks `AudioFinished` reached
//!   it; on its 41st run it plays the sound again on the kept entity and on its 46th stops it.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_script_guest::audio::{AudioFinished, AudioPlayback};
use concordia_script_guest::protocol::AssetRef;
use concordia_script_guest::{
    Module, ModuleDesc, OverlapBegan, OverlapEnded, Phase, RunCtx, describe_type, export_module,
    processor, value,
};
use serde::{Deserialize, Serialize};

/// An area's log of overlap signals: `"<tick> <B|E> <other> <sensor>"`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "play.Zone", default)]
pub struct Zone {
    /// The log.
    pub events: Vec<String>,
}

/// Spawns a weapon once and keeps its id.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "play.Armory", default)]
pub struct Armory {
    /// The weapon spawned, stored in the run that spawned it.
    pub weapon: Option<EntityId>,
    /// The tick it was spawned on.
    pub tick: u64,
}

/// A spawned weapon.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "play.Weapon", default)]
pub struct Weapon {
    /// The armory that spawned it.
    pub owner: Option<EntityId>,
}

/// Set on the weapon in its spawning run, through its reserved id.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "play.Tagged", default)]
pub struct Tagged {
    /// The tick.
    pub tick: u64,
}

/// Plays sounds and records what the simulation says about them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "play.Jukebox", default)]
pub struct Jukebox {
    /// The sound (`asset:…`).
    pub sound: String,
    /// Runs so far.
    pub runs: u32,
    /// The kept sound's entity.
    pub handle: Option<EntityId>,
    /// The one-shots' entities.
    pub oneshots: Vec<EntityId>,
    /// The kept sound's `AudioPlayback::is_playing` each run (from the second).
    pub playing: Vec<bool>,
    /// Its position each run (from the second; -1 without `AudioPlayback`).
    pub positions: Vec<f32>,
    /// The ticks `AudioFinished` reached it.
    pub finished: Vec<u64>,
    /// Errors the SDK returned.
    pub errors: Vec<String>,
}

/// The module.
pub struct Play;

impl Module for Play {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "play".into(),
            version: 1,
            components: vec![
                describe_type::<Zone>(),
                describe_type::<Armory>(),
                describe_type::<Weapon>(),
                describe_type::<Tagged>(),
                describe_type::<Jukebox>(),
            ],
            processors: vec![
                processor("play.zone", Phase::PostPhysics)
                    .writes::<Zone>()
                    .receives::<OverlapBegan>()
                    .receives::<OverlapEnded>()
                    .build(),
                processor("play.armory", Phase::PostPhysics)
                    .writes::<Armory>()
                    .build(),
                processor("play.jukebox", Phase::PostPhysics)
                    .writes::<Jukebox>()
                    .looks_up::<AudioPlayback>()
                    .receives::<AudioFinished>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "play.zone" => zone(ctx),
            "play.armory" => armory(ctx),
            "play.jukebox" => jukebox(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

fn zone(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut zones: Vec<Zone> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    let tick = ctx.tick();
    let mut log = |id: EntityId, line: String| {
        if let Some(row) = ids.iter().position(|r| *r == id) {
            zones[row].events.push(line);
        }
    };
    for (id, o) in ctx.signals::<OverlapEnded>()? {
        log(id, format!("{tick} E {} {}", o.other, o.other_sensor));
    }
    for (id, o) in ctx.signals::<OverlapBegan>()? {
        log(id, format!("{tick} B {} {}", o.other, o.other_sensor));
    }
    ctx.write(&zones)
}

fn armory(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut armories: Vec<Armory> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    let tick = ctx.tick();
    for (armory, id) in armories.iter_mut().zip(ids) {
        if armory.weapon.is_some() {
            continue;
        }
        let weapon = Weapon { owner: Some(id) };
        let spawned = ctx.spawn_actor(vec![value(&weapon)?]);
        ctx.set_parent(spawned, id);
        ctx.insert(spawned, &Tagged { tick })?;
        armory.weapon = Some(spawned);
        armory.tick = tick;
    }
    ctx.write(&armories)
}

fn jukebox(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut boxes: Vec<Jukebox> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    let tick = ctx.tick();
    let playbacks = ctx.lookup::<AudioPlayback>()?;
    let finished: Vec<EntityId> = ctx
        .signals::<AudioFinished>()?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    for (jukebox, id) in boxes.iter_mut().zip(ids) {
        if let Some(handle) = jukebox.handle {
            let playback = playbacks.get(handle)?;
            jukebox
                .playing
                .push(playback.as_ref().is_some_and(AudioPlayback::is_playing));
            jukebox
                .positions
                .push(playback.as_ref().map_or(-1.0, |p| p.position));
            if finished.contains(&handle) {
                jukebox.finished.push(tick);
            }
        }
        let outcome = act(ctx, jukebox, id);
        if let Err(e) = outcome {
            jukebox.errors.push(e);
        }
        jukebox.runs += 1;
    }
    ctx.write(&boxes)
}

/// What a jukebox does on this run.
fn act(ctx: &mut RunCtx<'_>, jukebox: &mut Jukebox, id: EntityId) -> Result<(), String> {
    let sound: AssetRef = jukebox.sound.parse().map_err(|e| format!("{e}"))?;
    match (jukebox.runs, jukebox.handle) {
        (0, _) => {
            jukebox.handle = Some(ctx.spawn_sound_attached(&sound, id, 0.0)?);
            let flat = ctx.play_sound_2d(&sound, -3.0)?;
            let placed = ctx.play_sound_at_location(&sound, Vec3::new(1.0, 0.0, 0.0), 0.0)?;
            jukebox.oneshots = vec![flat, placed];
            ctx.set_bus_volume_db(id, "SFX", -6.0)?;
            ctx.set_bus_mute(id, "Music", true)
        }
        (40, Some(handle)) => ctx.play_sound_on(handle, &sound, 0.0),
        (45, Some(handle)) => ctx.stop_sound(handle),
        _ => Ok(()),
    }
}

export_module!(Play);
