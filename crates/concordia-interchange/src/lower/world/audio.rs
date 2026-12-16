//! Audio (D5): sources → an `AudioEmitter` playing a generated `.cue.ron` (with `AudioPlayback`,
//! M21 21.38); the project's buses → a `.buses.ron`.

use concordia_assets::AssetRef;
use concordia_audio::{
    AudioEmitter, AudioPlayback, BusDef, BusEffect, BusEffectDef, BusLayout, Cue, CueSound,
    MAX_BUS_EFFECTS, Span, write_buses, write_cue,
};

use super::super::assets::Assets;
use super::super::ctx::{Ctx, entry, source};
use super::super::entity::{Lowered, named, not_mapped};
use super::super::{PlannedContent, PlannedFile};
use crate::IxId;
use crate::model::{IxAudioBus, IxAudioBusEffect, IxBusEffect};
use crate::report::{ReportCategory, Severity, SourceRef};

const C: ReportCategory = ReportCategory::Audio;

/// The engine's largest spatial distance (what "no limit" becomes).
const FAR: f64 = 10_000.0;

/// An `AudioSource`'s fields.
pub(crate) struct Source<'a> {
    pub clip: Option<&'a IxId>,
    pub volume: f32,
    pub looping: bool,
    pub spatial: bool,
    pub autoplay: bool,
    pub bus: Option<&'a str>,
    pub pitch: f32,
    pub min_distance: Option<f64>,
    pub max_distance: Option<f64>,
    pub max_instances: Option<u16>,
}

/// An emitter and its cue.
pub(crate) fn emitter(
    s: &Source<'_>,
    assets: &Assets<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let Some((clip, sound)) = s
        .clip
        .and_then(|c| Some((c, assets.plain(ctx, c.as_str())?)))
    else {
        return not_mapped(entry(
            Severity::Dropped,
            C,
            at.clone(),
            "clip",
            "the source plays no sound asset in the document; no emitter is made",
        ));
    };
    let cue = Cue {
        sounds: vec![CueSound {
            sound: AssetRef::Asset {
                id: sound,
                sub: None,
            },
            weight: 1,
        }],
        pitch_semitones: fixed(semitones(s.pitch, at, ctx)),
        bus: s.bus.unwrap_or(concordia_audio::MASTER).to_owned(),
        looping: s.looping,
        max_instances: s.max_instances.filter(|n| *n > 0),
        spatial: s.spatial.then(|| spatial(s, at, ctx)),
        ..Cue::default()
    };
    let name = clip.as_str().rsplit('/').next().unwrap_or("cue");
    let name = name.split_once('.').map_or(name, |(stem, _)| stem);
    let id = match write_cue(&cue) {
        Ok(text) => ctx.generate("audio", name, "cue.ron", text),
        Err(e) => {
            return not_mapped(entry(
                Severity::Blocked,
                C,
                at.clone(),
                "cue",
                format!("the generated cue is invalid ({e})"),
            ));
        }
    };
    let Some(id) = id else {
        return not_mapped(entry(Severity::Blocked, C, at.clone(), "cue", "no cue id"));
    };
    let volume_db = match s.volume > 0.0 {
        true => 20.0 * s.volume.log10(),
        false => concordia_audio::SILENCE_DB,
    };
    // The playback state lets translated scripts read `playing`, the position and the
    // `finished` signal (M21 21.38).
    Lowered::Mapped(vec![
        named(AudioEmitter {
            cue: AssetRef::Asset { id, sub: None },
            playing: s.autoplay,
            volume_db,
            pitch: 1.0,
            bus: None,
        }),
        named(AudioPlayback::default()),
    ])
}

fn fixed(v: f32) -> Span {
    Span { min: v, max: v }
}

/// A playback-rate ratio in semitones, within the cue's ±24.
fn semitones(pitch: f32, at: &SourceRef, ctx: &mut Ctx<'_>) -> f32 {
    let st = 12.0 * f64::from(pitch.max(1e-3)).log2();
    ctx.clamp(C, at, "pitch", st, (-24.0, 24.0))
}

fn spatial(s: &Source<'_>, at: &SourceRef, ctx: &mut Ctx<'_>) -> concordia_audio::Spatial {
    let min = s.min_distance.unwrap_or(1.0);
    let min = ctx.clamp(C, at, "min_distance", min, (1e-3, FAR));
    let max = match s.max_distance {
        Some(m) => m,
        None => {
            ctx.report(entry(
                Severity::Approximated,
                C,
                at.clone(),
                "max_distance",
                format!("the source fades without limit; the engine's cue stops at {FAR} units"),
            ));
            FAR
        }
    };
    let max = ctx.clamp(C, at, "max_distance", max, (f64::from(min), FAR));
    concordia_audio::Spatial {
        min_distance: min,
        max_distance: max,
    }
}

/// A bus's effect chain (M21 21.48): effects past the eighth or out of range are dropped and
/// reported.
fn effects(bus: &IxAudioBus, ctx: &mut Ctx<'_>) -> Vec<BusEffectDef> {
    let mut out = Vec::new();
    for (i, e) in bus.effects.iter().enumerate() {
        let def = bus_effect(e);
        let why = match def.effect.check() {
            Err(why) => why,
            Ok(()) if out.len() >= MAX_BUS_EFFECTS => {
                format!("a bus holds at most {MAX_BUS_EFFECTS} effects")
            }
            Ok(()) => {
                out.push(def);
                continue;
            }
        };
        ctx.report(entry(
            Severity::Dropped,
            C,
            source("", &bus.name, &format!("effects/{i}")),
            "bus_effect",
            format!("bus {:?}'s effect {i} is left out: {why}", bus.name),
        ));
    }
    out
}

/// The engine effect of an interchange one.
fn bus_effect(e: &IxAudioBusEffect) -> BusEffectDef {
    let effect = match e.effect {
        IxBusEffect::LowPass { cutoff_hz, q } => BusEffect::LowPass {
            cutoff_hz: cutoff_hz as f32,
            q: q as f32,
        },
        IxBusEffect::HighPass { cutoff_hz, q } => BusEffect::HighPass {
            cutoff_hz: cutoff_hz as f32,
            q: q as f32,
        },
        IxBusEffect::PitchShift { pitch_scale } => BusEffect::PitchShift {
            pitch_scale: pitch_scale as f32,
        },
    };
    BusEffectDef {
        effect,
        bypass: e.bypass,
    }
}

/// The project's buses as `<dest>/audio/default_bus_layout.buses.ron`.
pub(crate) fn buses(buses: &[IxAudioBus], ctx: &mut Ctx<'_>) -> Option<PlannedFile> {
    if buses.is_empty() {
        return None;
    }
    let layout = BusLayout {
        buses: buses
            .iter()
            .map(|b| BusDef {
                name: b.name.clone(),
                gain_db: b.volume_db as f32,
                mute: b.mute,
                send: b.send.clone().filter(|s| s != concordia_audio::MASTER),
                effects: effects(b, ctx),
            })
            .collect(),
    };
    let path = format!("{}/audio/default_bus_layout.buses.ron", ctx.opts.dest);
    let at = source("", "audio_buses", "");
    match write_buses(&layout) {
        Ok(text) => {
            ctx.report(entry(
                Severity::Info,
                C,
                at,
                "audio_buses",
                format!("the bus layout is {path}; set [audio] buses in the project to use it"),
            ));
            Some(PlannedFile {
                path,
                content: PlannedContent::Text(text),
                asset: None,
                origin: None,
            })
        }
        Err(e) => {
            ctx.report(entry(
                Severity::Blocked,
                C,
                at,
                "audio_buses",
                format!("the bus layout is invalid ({e}); the engine's default buses apply"),
            ));
            None
        }
    }
}
