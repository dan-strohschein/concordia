//! Audio (D5): stream players → interchange audio sources (lowered to emitters and cues), and
//! the project's `AudioBusLayout` → interchange buses.

use std::collections::BTreeMap;

use concordia_interchange::{
    IxAssetKind, IxAudioBus, IxAudioBusEffect, IxBusEffect, IxComponent, IxDocument,
    ReportCategory, ReportEntry, Severity, SourceRef,
};

use super::res::Res;
use crate::map::mappers::{boolean, float, int};
use crate::map::project_mapper::{ProjectMapper, ProjectView};
use crate::map::registry::NodeMapper;
use crate::map::value::{file_asset, file_id, number};
use crate::map::view::{MappedNode, NodeView, Resolved};
use crate::res_path::ResPath;
use crate::text::GodotVariant;
use crate::uid::project_files;

const C: ReportCategory = ReportCategory::Audio;

/// Maps `AudioStreamPlayer` and `AudioStreamPlayer3D`.
pub(crate) struct StreamPlayer;

impl NodeMapper for StreamPlayer {
    fn name(&self) -> &'static str {
        "stream_player"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let Some(clip) = stream(node, out) else {
            return;
        };
        let spatial = node.ctx.is_a(node.type_name, "AudioStreamPlayer3D");
        let volume_db = float(node, out, C, "volume_db", 0.0);
        let bus = match node.get("bus").and_then(GodotVariant::as_str) {
            Some(b) => b.to_owned(),
            None => "Master".to_owned(),
        };
        let polyphony = int(node, out, C, "max_polyphony", 1).clamp(1, i64::from(u16::MAX));
        let (min_distance, max_distance) = match spatial {
            true => distances(node, out),
            false => (None, None),
        };
        if node
            .get("doppler_tracking")
            .is_some_and(|v| v.as_int() != Some(0))
        {
            out.reject(C, "doppler_tracking", "the engine applies no Doppler shift");
        }
        let autoplay = boolean(node, out, C, "autoplay", false);
        let pitch = float(node, out, C, "pitch_scale", 1.0).max(1e-3) as f32;
        out.components.push(IxComponent::AudioSource {
            clip: Some(clip),
            volume: 10f64.powf(volume_db / 20.0) as f32,
            looping: false,
            spatial,
            autoplay,
            bus: Some(bus),
            pitch,
            min_distance,
            max_distance,
            max_instances: Some(polyphony as u16),
        });
    }
}

/// The stream's file, registered as an audio asset.
fn stream(node: &NodeView<'_>, out: &mut MappedNode) -> Option<concordia_interchange::IxId> {
    match node.resource("stream") {
        Some(Resolved::External { path, .. }) => {
            let id = file_id(&path);
            out.assets.push(file_asset(&path, IxAssetKind::Audio));
            Some(id)
        }
        Some(Resolved::Internal { .. }) => {
            out.reject(
                C,
                "stream",
                "generated streams (playlists, randomizers, generators) have no engine sound; no \
                 emitter is made",
            );
            None
        }
        None => {
            out.reject(
                C,
                "stream",
                "the player has no stream, so no emitter is made",
            );
            None
        }
    }
}

/// A 3D player's full-volume and silent distances (Godot's `unit_size` and `max_distance`).
fn distances(node: &NodeView<'_>, out: &mut MappedNode) -> (Option<f64>, Option<f64>) {
    let unit = float(node, out, C, "unit_size", 10.0);
    let max = float(node, out, C, "max_distance", 0.0);
    out.note(
        Severity::Approximated,
        C,
        "attenuation_model",
        "attenuation_model",
        "Godot attenuates by its model from unit_size; the engine is full volume to \
         min_distance and fades to max_distance",
    );
    (Some(unit), (max > 0.0).then_some(max))
}

/// Imports every audio file in the project as a sound (M21 21.38): Godot imports each one, and
/// scripts load and play them by path (`preload("res://sfx/hit.ogg")`), so a sound no scene
/// player names is still an engine sound asset (Unreal's Sound Waves in the content browser).
/// WAV and Ogg Vorbis are read; an MP3 is reported Dropped (the engine has no MP3 decoder). A
/// surround sound (3 to 8 channels) is folded to stereo on import, reported Approximated
/// (M21 21.42).
pub(crate) struct AudioFiles;

/// How much of a sound file is read to find its channel count (its headers come first).
const HEADER_BYTES: u64 = 1 << 20;

/// Extensions imported as sounds.
const SOUND_EXTENSIONS: &[&str] = &["wav", "ogg"];

impl ProjectMapper for AudioFiles {
    fn name(&self) -> &'static str {
        "audio_files"
    }

    fn map(&self, project: &ProjectView<'_>, doc: &mut IxDocument) {
        let root = project.root;
        let files: Vec<ResPath> = project_files(root)
            .files
            .iter()
            .filter_map(|f| ResPath::from_fs(root, f))
            .collect();
        for path in &files {
            let rel = path.relative();
            let ext = rel
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "mp3" {
                doc.report.push(mp3_dropped(path));
                continue;
            }
            if !SOUND_EXTENSIONS.contains(&ext.as_str()) || doc.assets.iter().any(|a| a.path == rel)
            {
                continue;
            }
            doc.assets.push(file_asset(path, IxAssetKind::Audio));
        }
        doc.assets.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
        let folded: Vec<ReportEntry> = doc
            .assets
            .iter()
            .filter(|a| a.kind == IxAssetKind::Audio)
            .filter_map(|a| surround(root, &a.path))
            .collect();
        for e in folded {
            doc.report.push(e);
        }
    }
}

/// The Info entry of a sound with more than two channels, which the engine plays
/// folded to stereo.
fn surround(root: &std::path::Path, rel: &str) -> Option<ReportEntry> {
    use std::io::Read as _;
    let path = ResPath::from_relative(rel).ok()?;
    let mut bytes = Vec::new();
    std::fs::File::open(path.to_fs(root))
        .ok()?
        .take(HEADER_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let is_ogg = rel.to_ascii_lowercase().ends_with(".ogg");
    let downmix = concordia_audio::source_downmix(&bytes, is_ogg).ok()?;
    let note = downmix.note()?;
    Some(
        ReportEntry::new(
            Severity::Info,
            C,
            SourceRef {
                file: file_id(&path).to_string(),
                object: String::new(),
                property_path: String::new(),
            },
            "channels",
            format!(
                "the engine's mixer is stereo end to end, so on import it is {note}; on a \
                 stereo device this is what a multichannel mixer plays (measured equal to \
                 BS.775 within 1e-6 for a 5.1 test signal)"
            ),
        )
        .with_fallback("stereo downmix"),
    )
}

/// Why an MP3 isn't imported.
fn mp3_dropped(path: &ResPath) -> ReportEntry {
    ReportEntry::new(
        Severity::Dropped,
        C,
        SourceRef {
            file: file_id(path).to_string(),
            object: String::new(),
            property_path: String::new(),
        },
        "mp3",
        "the engine decodes WAV and Ogg Vorbis, not MP3; convert it to Ogg Vorbis to import it"
            .to_owned(),
    )
}

/// Maps the project's bus layout (`audio/buses/default_bus_layout`).
pub(crate) struct BusLayout;

impl ProjectMapper for BusLayout {
    fn name(&self) -> &'static str {
        "bus_layout"
    }

    fn map(&self, project: &ProjectView<'_>, doc: &mut IxDocument) {
        let path = project
            .settings
            .audio()
            .ok()
            .and_then(|a| a.default_bus_layout)
            .or_else(|| ResPath::new("res://default_bus_layout.tres").ok());
        let Some(path) = path else { return };
        let Some(res) = Res::of_file(project.ctx, &path) else {
            return;
        };
        let at = |key: &str| SourceRef {
            file: file_id(&path).to_string(),
            object: String::new(),
            property_path: key.to_owned(),
        };
        let (buses, entries) = buses(&res, &at);
        doc.audio_buses = buses;
        doc.report.entries.extend(entries);
    }
}

/// The buses in index order (bus 0 is the master), with their effect chains (M21 21.48).
fn buses(res: &Res<'_>, at: &dyn Fn(&str) -> SourceRef) -> (Vec<IxAudioBus>, Vec<ReportEntry>) {
    let mut by_index: BTreeMap<u32, IxAudioBus> = BTreeMap::new();
    let mut slots: BTreeMap<(u32, u32), Slot<'_>> = BTreeMap::new();
    let mut entries = Vec::new();
    let mut notes = Vec::new();
    let mut drop = |key: &str, why: &str| {
        entries.push(ReportEntry::new(
            Severity::Dropped,
            C,
            at(key),
            key,
            why.to_owned(),
        ));
    };
    for p in res.properties {
        let Some((index, field)) = p
            .key
            .strip_prefix("bus/")
            .and_then(|rest| rest.split_once('/'))
            .and_then(|(i, f)| Some((i.parse::<u32>().ok()?, f)))
        else {
            drop(&p.key, "not a bus setting");
            continue;
        };
        let bus = by_index.entry(index).or_insert_with(|| IxAudioBus {
            name: match index {
                0 => "Master".to_owned(),
                i => format!("Bus {i}"),
            },
            volume_db: 0.0,
            mute: false,
            send: (index > 0).then(|| "Master".to_owned()),
            effects: Vec::new(),
        });
        match (field, &p.value) {
            ("name", v) => bus.name = v.as_str().unwrap_or(&bus.name).to_owned(),
            ("volume_db", v) => bus.volume_db = number(v).unwrap_or(0.0),
            ("mute", GodotVariant::Bool(b)) => bus.mute = *b,
            ("send", v) if index > 0 => bus.send = v.as_str().map(str::to_owned),
            ("solo", GodotVariant::Bool(false)) | ("bypass_fx", GodotVariant::Bool(false)) => {}
            (f, v) if f.starts_with("effect/") => match effect_key(f) {
                Some((slot, "effect")) => {
                    slots.entry((index, slot)).or_default().effect = Some((&p.key, v))
                }
                Some((slot, "enabled")) => {
                    slots.entry((index, slot)).or_default().enabled = v.as_bool().unwrap_or(true)
                }
                _ => drop(&p.key, "not a bus effect setting"),
            },
            _ => drop(&p.key, "this bus setting has no engine equivalent"),
        }
    }
    for ((index, _), slot) in slots {
        let Some((key, value)) = slot.effect else {
            continue;
        };
        let Some(effect) = res.follow_value(value) else {
            drop(
                key,
                "the effect resource doesn't load; the bus plays without it",
            );
            continue;
        };
        match bus_effect(&effect) {
            Ok((effect, note)) => {
                if let Some(note) = note {
                    notes.push(ReportEntry::new(
                        Severity::Approximated,
                        C,
                        at(key),
                        key,
                        note,
                    ));
                }
                if let Some(bus) = by_index.get_mut(&index) {
                    bus.effects.push(IxAudioBusEffect {
                        effect,
                        bypass: !slot.enabled,
                    });
                }
            }
            Err(why) => drop(key, &why),
        }
    }
    entries.extend(notes);
    (by_index.into_values().collect(), entries)
}

/// One bus effect slot as the layout file lists it.
struct Slot<'a> {
    effect: Option<(&'a str, &'a GodotVariant)>,
    enabled: bool,
}

impl Default for Slot<'_> {
    fn default() -> Self {
        Self {
            effect: None,
            enabled: true,
        }
    }
}

/// `effect/<slot>/<field>` → (slot, field).
fn effect_key(field: &str) -> Option<(u32, &str)> {
    let (slot, rest) = field.strip_prefix("effect/")?.split_once('/')?;
    Some((slot.parse().ok()?, rest))
}

/// Godot's filter resonance as a Q: 0.5 (Godot's default) is flat, Butterworth's 1/√2.
fn resonance_q(resonance: f64) -> f64 {
    (resonance * std::f64::consts::SQRT_2).clamp(0.1, 20.0)
}

/// A Godot bus effect resource as an engine effect, and an Approximated note; other effects are
/// refused with the reason.
fn bus_effect(res: &Res<'_>) -> Result<(IxBusEffect, Option<String>), String> {
    let filter = || {
        let cutoff_hz = res.float("cutoff_hz", 2000.0).clamp(10.0, 20_000.0);
        let q = resonance_q(res.float("resonance", 0.5));
        (cutoff_hz, q)
    };
    let slope = "the engine's filters are 12 dB/octave biquads; Godot's resonance r is Q = r·√2";
    match res.type_name {
        "AudioEffectLowPassFilter" => {
            let (cutoff_hz, q) = filter();
            Ok((
                IxBusEffect::LowPass { cutoff_hz, q },
                Some(slope.to_owned()),
            ))
        }
        "AudioEffectHighPassFilter" => {
            let (cutoff_hz, q) = filter();
            Ok((
                IxBusEffect::HighPass { cutoff_hz, q },
                Some(slope.to_owned()),
            ))
        }
        "AudioEffectPitchShift" => {
            let pitch_scale = res.float("pitch_scale", 1.0).clamp(0.01, 16.0);
            let note =
                (res.get("fft_size").is_some() || res.get("oversampling").is_some()).then(|| {
                    "the engine's pitch shifter is a delay line with a 2048-frame window; fft_size \
                     and oversampling don't apply"
                        .to_owned()
                });
            Ok((IxBusEffect::PitchShift { pitch_scale }, note))
        }
        other => Err(format!(
            "{other} has no engine bus effect (low-pass, high-pass and pitch shift are kept); \
             the bus plays without it"
        )),
    }
}
