//! `anim.clip_get` (M20 20.2): one clip in full for the Sequence editor: its header, events,
//! control curves and bone parts, and bone samples on request.

use std::collections::BTreeMap;

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_assets::{AssetRef, ChannelPath, ClipData, NotifyLayout};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::resolve::{ResolvedClip, resolve_clip};
use crate::clip::{PartSample, sample_channel};
use crate::clip_text::{BoneTrack, Clip, Key, Notifies};
use crate::edits::imported_layout;
use crate::key_methods::invalid;
use crate::posing::{DEFAULT_IMPORTED_RATE, euler_degrees};

/// Read a clip for the animation editor: a .clip.ron path or an imported asset:<id>#clip/<name>. Returns its header, events, control curves (text clips) and animated bone parts with their key frames; with "samples": true also each bone's local translation, rotation (Euler degrees) and scale per frame in from..=to (all bones, or "bones").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimClipGet;

/// `anim.clip_get` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClipGetParams {
    /// The clip: a .clip.ron path or asset:<id>#clip/<name>.
    pub clip: String,
    /// Include per-frame bone samples (default false: they can be large).
    #[serde(default)]
    pub samples: bool,
    /// The bones to sample (default all the clip animates).
    #[serde(default)]
    pub bones: Option<Vec<String>>,
    /// The first frame sampled (default 0).
    #[serde(default)]
    pub from: Option<u32>,
    /// The last frame sampled (default the clip's last).
    #[serde(default)]
    pub to: Option<u32>,
}

/// Where a clip comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[allow(non_camel_case_types)]
pub enum ClipKind {
    /// A .clip.ron: everything is editable.
    text,
    /// Imported from a model: its motion is read-only (Create Editable Copy), its events editable.
    imported,
}

/// One event firing (a notify).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct EventRow {
    /// What happens.
    pub name: String,
    /// Which firing of `name` it is, in frame order (what edits address).
    pub index: u32,
    /// When, in frames.
    pub frame: f32,
    /// Its notify track.
    pub track: String,
}

/// One animated part of a bone and the frames it is keyed at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct BonePart {
    /// "translation", "rotation" or "scale".
    pub part: String,
    /// Keyed frames, ascending.
    pub keys: Vec<f32>,
}

/// One bone the clip animates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct BoneRow {
    /// The bone.
    pub bone: String,
    /// Its animated parts.
    pub parts: Vec<BonePart>,
}

/// One bone's local transform at each frame from `from` (parts the clip doesn't animate absent).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct BoneSamples {
    /// The bone.
    pub bone: String,
    /// The first frame.
    pub from: u32,
    /// Translations, one per frame.
    pub translation: Option<Vec<[f32; 3]>>,
    /// Rotations as Euler degrees, one per frame.
    pub rotation: Option<Vec<[f32; 3]>>,
    /// Scales, one per frame.
    pub scale: Option<Vec<[f32; 3]>>,
}

/// `anim.clip_get` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClipGetResult {
    /// Text or imported.
    pub kind: ClipKind,
    /// Whether the motion is read-only (imported clips; events stay editable).
    pub read_only: bool,
    /// The .clip.ron path (text clips).
    pub path: Option<String>,
    /// The asset (imported clips).
    pub asset: Option<String>,
    /// Frames per second.
    pub rate: f32,
    /// Length in frames.
    pub frames: f32,
    /// Whether it loops (text clips; imported clips loop as their player says).
    pub looping: Option<bool>,
    /// The rig its control curves key (text clips).
    pub rig: Option<AssetRef>,
    /// Notify tracks, top to bottom.
    pub tracks: Vec<String>,
    /// Every event firing, by frame then name.
    pub events: Vec<EventRow>,
    /// Control curves by channel (text clips).
    pub curves: BTreeMap<String, Vec<Key>>,
    /// Additive bone layers by channel (text clips).
    pub layers: BTreeMap<String, Vec<Key>>,
    /// The imported clip a copy was sampled from (text clips).
    pub source: Option<AssetRef>,
    /// The model the editor previews it on (text clips).
    pub preview_mesh: Option<AssetRef>,
    /// Animated bones, by name.
    pub bones: Vec<BoneRow>,
    /// Per-frame samples (with `samples`).
    pub samples: Vec<BoneSamples>,
}

impl Method for AnimClipGet {
    const NAME: &'static str = "anim.clip_get";
    const MUTATES: bool = false;
    type Params = ClipGetParams;
    type Result = ClipGetResult;

    fn call(engine: &mut Engine, _: &CallCtx, p: ClipGetParams) -> Result<ClipGetResult, ApiError> {
        let resolved = resolve_clip(engine, &p.clip, "/clip")?;
        let mut result = match &resolved {
            ResolvedClip::Text { path, clip } => text_result(path.clone(), clip),
            ResolvedClip::Imported { asset, data } => {
                // The layout is cosmetic: a sidecar that can't say leaves one track.
                let layout = imported_layout(engine, asset).unwrap_or_default();
                imported_result(asset, data, &layout)
            }
        };
        if p.samples {
            let range = frame_range(&p, result.frames)?;
            let bones = chosen_bones(&p, &result.bones)?;
            result.samples = match &resolved {
                ResolvedClip::Text { clip, .. } => text_samples(clip, &bones, range),
                ResolvedClip::Imported { data, .. } => {
                    imported_samples(data, result.rate, &bones, range)
                }
            };
        }
        Ok(result)
    }
}

fn text_result(path: String, clip: &Clip) -> ClipGetResult {
    let (tracks, events) = event_rows(Notifies::of_text(clip));
    let bones = clip
        .bones
        .iter()
        .map(|(bone, track)| BoneRow {
            bone: bone.clone(),
            parts: text_parts(track),
        })
        .collect();
    ClipGetResult {
        kind: ClipKind::text,
        read_only: false,
        path: Some(path),
        asset: None,
        rate: clip.rate as f32,
        frames: clip.frames as f32,
        looping: Some(clip.looping),
        rig: clip.rig.clone(),
        tracks,
        events,
        curves: clip.curves.clone(),
        layers: clip.layers.clone(),
        source: clip.source.clone(),
        preview_mesh: clip.preview_mesh.clone(),
        bones,
        samples: Vec::new(),
    }
}

/// A text bone track's parts: one key per frame of each part it holds.
fn text_parts(track: &BoneTrack) -> Vec<BonePart> {
    [
        ("translation", track.translation.len()),
        ("rotation", track.rotation.len()),
        ("scale", track.scale.len()),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .map(|(part, n)| BonePart {
        part: part.to_owned(),
        keys: (0..n).map(|f| f as f32).collect(),
    })
    .collect()
}

fn imported_result(asset: &AssetRef, data: &ClipData, layout: &NotifyLayout) -> ClipGetResult {
    let rate = imported_rate(data);
    let (tracks, events) = event_rows(Notifies::of_imported(&data.events, layout, rate));
    let mut bones: BTreeMap<String, Vec<BonePart>> = BTreeMap::new();
    for channel in &data.channels {
        let Some(part) = part_name(channel.path) else {
            continue;
        };
        bones
            .entry(channel.target_name.clone())
            .or_default()
            .push(BonePart {
                part: part.to_owned(),
                keys: channel.times.iter().map(|t| t * rate).collect(),
            });
    }
    ClipGetResult {
        kind: ClipKind::imported,
        read_only: true,
        path: None,
        asset: Some(asset.to_string()),
        rate,
        frames: data.duration * rate,
        looping: None,
        rig: None,
        tracks,
        events,
        curves: BTreeMap::new(),
        layers: BTreeMap::new(),
        source: None,
        preview_mesh: None,
        bones: bones
            .into_iter()
            .map(|(bone, parts)| BoneRow { bone, parts })
            .collect(),
        samples: Vec::new(),
    }
}

fn imported_rate(data: &ClipData) -> f32 {
    data.frame_rate
        .filter(|r| r.is_finite() && *r > 0.0)
        .unwrap_or(DEFAULT_IMPORTED_RATE)
}

fn part_name(path: ChannelPath) -> Option<&'static str> {
    match path {
        ChannelPath::Translation => Some("translation"),
        ChannelPath::Rotation => Some("rotation"),
        ChannelPath::Scale => Some("scale"),
        ChannelPath::Weights => None,
    }
}

/// The notify tracks, and every firing with its index, by frame then name.
fn event_rows(notifies: Notifies) -> (Vec<String>, Vec<EventRow>) {
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    let mut events: Vec<EventRow> = notifies
        .firings
        .into_iter()
        .map(|f| {
            let index = seen.entry(f.name.clone()).or_default();
            let row = EventRow {
                index: *index,
                name: f.name,
                frame: f.frame,
                track: f.track,
            };
            *index += 1;
            row
        })
        .collect();
    events.sort_by(|a, b| {
        a.frame
            .total_cmp(&b.frame)
            .then_with(|| a.name.cmp(&b.name))
    });
    (notifies.tracks, events)
}

/// The frames to sample, checked against the clip's length.
fn frame_range(p: &ClipGetParams, frames: f32) -> Result<(u32, u32), ApiError> {
    let last = frames.ceil().max(0.0) as u32;
    let from = p.from.unwrap_or(0);
    let to = p.to.unwrap_or(last);
    if to > last {
        return Err(invalid(format!("to {to} is past the clip's last frame {last}")).at("/to"));
    }
    if from > to {
        return Err(invalid(format!("from {from} is after to {to}")).at("/from"));
    }
    Ok((from, to))
}

/// The bones asked for, each one the clip animates.
fn chosen_bones(p: &ClipGetParams, rows: &[BoneRow]) -> Result<Vec<String>, ApiError> {
    let Some(asked) = &p.bones else {
        return Ok(rows.iter().map(|r| r.bone.clone()).collect());
    };
    for (i, bone) in asked.iter().enumerate() {
        if !rows.iter().any(|r| &r.bone == bone) {
            return Err(invalid(format!("the clip doesn't animate bone {bone:?}"))
                .at(format!("/bones/{i}")));
        }
    }
    Ok(asked.clone())
}

/// A text clip's bone samples as it plays: layers folded in.
fn text_samples(clip: &Clip, bones: &[String], (from, to): (u32, u32)) -> Vec<BoneSamples> {
    let window = |n: usize| (from as usize).min(n)..(to as usize + 1).min(n);
    let layered = clip.layered_bones(Some(bones));
    bones
        .iter()
        .filter_map(|bone| {
            let track = layered.get(bone)?;
            let some = |v: Vec<[f32; 3]>| (!v.is_empty()).then_some(v);
            Some(BoneSamples {
                bone: bone.clone(),
                from,
                translation: some(track.translation[window(track.translation.len())].to_vec()),
                rotation: some(
                    track.rotation[window(track.rotation.len())]
                        .iter()
                        .map(|q| euler_degrees(concordia_core::math::Quat::from_array(*q)))
                        .collect(),
                ),
                scale: some(track.scale[window(track.scale.len())].to_vec()),
            })
        })
        .collect()
}

fn imported_samples(
    data: &ClipData,
    rate: f32,
    bones: &[String],
    (from, to): (u32, u32),
) -> Vec<BoneSamples> {
    let times: Vec<f32> = (from..=to).map(|f| f as f32 / rate).collect();
    bones
        .iter()
        .map(|bone| {
            let mut out = BoneSamples {
                bone: bone.clone(),
                from,
                ..BoneSamples::default()
            };
            for channel in data.channels.iter().filter(|c| &c.target_name == bone) {
                let values = sample_channel(channel, &times);
                match channel.path {
                    ChannelPath::Translation => out.translation = Some(vectors(&values)),
                    ChannelPath::Scale => out.scale = Some(vectors(&values)),
                    ChannelPath::Rotation => {
                        out.rotation = Some(
                            values
                                .iter()
                                .filter_map(|v| match v {
                                    PartSample::Rotation(q) => Some(euler_degrees(*q)),
                                    PartSample::Vec3(_) => None,
                                })
                                .collect(),
                        );
                    }
                    ChannelPath::Weights => {}
                }
            }
            out
        })
        .collect()
}

fn vectors(values: &[PartSample]) -> Vec<[f32; 3]> {
    values
        .iter()
        .filter_map(|v| match v {
            PartSample::Vec3(v) => Some(*v),
            PartSample::Rotation(_) => None,
        })
        .collect()
}
