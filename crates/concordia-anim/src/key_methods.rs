//! `anim.key_set`, `anim.key_delete` and `anim.key_get` (M12 12.10b, ADR-0264): keys on a
//! `.clip.ron`'s control channels, each edit one attributed document transaction.

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_assets::AssetRef;
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::clip_text::{
    Clip, ClipCurves, ClipDiagnostic, Key, KeyGroup, describe, group, group_mut, keys_curve,
    put_key, read_clip, write_clip,
};
use crate::curve::{Interp, Tangent};
use crate::preview::Previews;

/// The clip file extension.
pub const CLIP_EXTENSION: &str = ".clip.ron";

/// Frames per second of a clip `anim.key_set` creates without a `rate`.
const DEFAULT_RATE: u32 = 30;

/// Set keys on one clip's control channels (e.g. {"path": "assets/anim/clips/wave.clip.ron", "rig": "asset:<rig id>", "keys": [{"channel": "hand_ik.translation.y", "frame": 12, "value": 1.6}]}), creating the clip if it doesn't exist (it then needs `rig`). A key on a frame that already has one replaces it. Channels are "<control>.<field>[.<axis>]": translation/rotation/scale need an axis (x, y, z; rotations in degrees), value for number, flag and vector controls. One undo step per call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimKeySet;

/// One key to set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct KeySpec {
    /// The channel, e.g. "foot_l_ik.translation.y".
    pub channel: String,
    /// The frame (0..=the clip's frames).
    pub frame: u32,
    /// The value (degrees for rotation axes).
    pub value: f32,
    /// How the segment after it is interpolated: Constant, Linear or Cubic (default).
    pub interp: Option<Interp>,
    /// Its tangents: Auto (default; never overshoots), Flat, or {"User": [in, out]} slopes per frame.
    pub tangent: Option<Tangent>,
}

/// `anim.key_set` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct KeySetParams {
    /// Project-relative clip path ending in .clip.ron.
    pub path: String,
    /// The keys, on any of the clip's channels.
    pub keys: Vec<KeySpec>,
    /// Curves (control channels, the default) or layers (additive bone channels).
    #[serde(default)]
    pub target: Option<KeyGroup>,
    /// The rig whose controls the channels key ("asset:<id>" of a .rig.ron); needed to create a clip.
    pub rig: Option<AssetRef>,
    /// Frames per second (default 30 for a new clip).
    pub rate: Option<u32>,
    /// Length in frames (default for a new clip: its last key's frame, at least 1).
    pub frames: Option<u32>,
    /// Whether it loops (default true for a new clip).
    pub looping: Option<bool>,
    /// Who is keying (required; journaled).
    pub actor: Option<Actor>,
}

/// `anim.key_set` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct KeySetResult {
    /// The clip written.
    pub path: String,
    /// The file didn't exist before.
    pub created: bool,
    /// The file's text changed (false: every key was already there).
    pub changed: bool,
    /// Keys set.
    pub keys: u32,
    /// The clip's length in frames.
    pub frames: u32,
}

/// Delete keys by frame range (inclusive), on one channel or every channel of a clip. A channel left with no keys is removed. One undo step; nothing in range is no edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimKeyDelete;

/// `anim.key_delete` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct KeyDeleteParams {
    /// Project-relative clip path ending in .clip.ron.
    pub path: String,
    /// Curves (control channels, the default) or layers (additive bone channels).
    #[serde(default)]
    pub target: Option<KeyGroup>,
    /// The channel (default: every channel).
    pub channel: Option<String>,
    /// The first frame of the range.
    pub from: u32,
    /// The last frame of the range (inclusive).
    pub to: u32,
    /// Who is deleting (required; journaled).
    pub actor: Option<Actor>,
}

/// `anim.key_delete` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct KeyDeleteResult {
    /// The clip.
    pub path: String,
    /// Keys removed.
    pub removed: u32,
    /// Channels removed because their last key went.
    pub channels_removed: Vec<String>,
}

/// Read a clip's keys in a frame range, and its channels' values sampled at given (fractional) frames exactly as live playback samples them (looping clips wrap, others hold their ends).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimKeyGet;

/// `anim.key_get` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct KeyGetParams {
    /// Project-relative clip path ending in .clip.ron.
    pub path: String,
    /// Curves (control channels, the default) or layers (additive bone channels).
    #[serde(default)]
    pub target: Option<KeyGroup>,
    /// The channel (default: every channel).
    pub channel: Option<String>,
    /// The first frame of keys to list (default 0).
    pub from: Option<u32>,
    /// The last frame of keys to list, inclusive (default: the clip's end).
    pub to: Option<u32>,
    /// Frames to sample each channel at.
    pub frames: Option<Vec<f32>>,
}

/// `anim.key_get` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct KeyGetResult {
    /// Frames per second.
    pub rate: u32,
    /// Length in frames.
    pub frames: u32,
    /// Whether it loops.
    pub looping: bool,
    /// The rig its channels key.
    pub rig: Option<AssetRef>,
    /// The channels asked for, sorted.
    pub channels: Vec<ChannelReport>,
}

/// One channel's keys and samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ChannelReport {
    /// The channel.
    pub channel: String,
    /// Its keys in the range.
    pub keys: Vec<Key>,
    /// Its value at each requested frame, in request order.
    pub samples: Vec<KeySample>,
}

/// A channel's value at a frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub struct KeySample {
    /// The frame asked for.
    pub frame: f32,
    /// The value there.
    pub value: f32,
}

impl Method for AnimKeySet {
    const NAME: &'static str = "anim.key_set";
    const MUTATES: bool = true;
    type Params = KeySetParams;
    type Result = KeySetResult;

    fn call(engine: &mut Engine, ctx: &CallCtx, p: KeySetParams) -> Result<KeySetResult, ApiError> {
        set_keys(engine, ctx, Self::NAME, p)
    }
}

/// `anim.key_set`'s edit for any method: `p`'s keys set on its clip (created if absent) and
/// checked against the clip's rig, as one undoable document edit labelled `label`.
pub fn set_keys(
    engine: &mut Engine,
    ctx: &CallCtx,
    label: &str,
    p: KeySetParams,
) -> Result<KeySetResult, ApiError> {
    let existing = read_clip_file(engine, &p.path)?;
    let created = existing.is_none();
    let mut clip = existing.unwrap_or_else(|| new_clip(&p));
    apply_header(&mut clip, &p);
    let on = p.target.unwrap_or(KeyGroup::curves);
    for key in &p.keys {
        set_key(&mut clip, on, key);
    }
    check_controls(engine, &clip)?;
    let changed = write(engine, ctx, label, &p.path, &clip)?;
    Ok(KeySetResult {
        path: p.path,
        created,
        changed,
        keys: count(p.keys.len()),
        frames: clip.frames,
    })
}

impl Method for AnimKeyDelete {
    const NAME: &'static str = "anim.key_delete";
    const MUTATES: bool = true;
    type Params = KeyDeleteParams;
    type Result = KeyDeleteResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: KeyDeleteParams,
    ) -> Result<KeyDeleteResult, ApiError> {
        check_range(p.from, p.to)?;
        let mut clip = existing(engine, &p.path)?;
        let on = p.target.unwrap_or(KeyGroup::curves);
        let channels = chosen(&clip, on, p.channel.as_deref())?;
        let (removed, channels_removed) = delete_keys(&mut clip, on, &channels, p.from, p.to);
        if removed > 0 {
            write(engine, ctx, Self::NAME, &p.path, &clip)?;
        }
        Ok(KeyDeleteResult {
            path: p.path,
            removed,
            channels_removed,
        })
    }
}

impl Method for AnimKeyGet {
    const NAME: &'static str = "anim.key_get";
    const MUTATES: bool = false;
    type Params = KeyGetParams;
    type Result = KeyGetResult;

    fn call(engine: &mut Engine, _: &CallCtx, p: KeyGetParams) -> Result<KeyGetResult, ApiError> {
        let clip = existing(engine, &p.path)?;
        let (from, to) = (p.from.unwrap_or(0), p.to.unwrap_or(clip.frames));
        check_range(from, to)?;
        let on = p.target.unwrap_or(KeyGroup::curves);
        let channels = chosen(&clip, on, p.channel.as_deref())?;
        let curves = ClipCurves::new(&clip).map_err(|e| clip_error(&p.path, &e, "/path"))?;
        let frames = p.frames.unwrap_or_default();
        let channels = channels
            .iter()
            .map(|name| report(group(&clip, on), &curves, name, from, to, &frames))
            .collect();
        Ok(KeyGetResult {
            rate: clip.rate,
            frames: clip.frames,
            looping: clip.looping,
            rig: clip.rig,
            channels,
        })
    }
}

/// The project's clip at `path`, or `None` when the file doesn't exist; an unreadable one is an
/// error.
pub fn read_clip_file(engine: &Engine, path: &str) -> Result<Option<Clip>, ApiError> {
    let Some(text) = engine.read_text(path, CLIP_EXTENSION)? else {
        return Ok(None);
    };
    read_clip(&text)
        .map(Some)
        .map_err(|e| clip_error(path, &e, "/path"))
}

/// The clip at `path`, which must exist.
pub(crate) fn existing(engine: &Engine, path: &str) -> Result<Clip, ApiError> {
    read_clip_file(engine, path)?
        .ok_or_else(|| invalid(format!("no clip at {path}; anim.key_set creates one")).at("/path"))
}

/// Writes `clip` as canonical text, one undoable edit labelled `label`; whether the text changed.
fn write(
    engine: &mut Engine,
    ctx: &CallCtx,
    label: &str,
    path: &str,
    clip: &Clip,
) -> Result<bool, ApiError> {
    let text = write_clip(clip).map_err(|e| clip_error(path, &e, "/keys"))?;
    engine.write_text(ctx, label, path, CLIP_EXTENSION, &text)
}

/// A new clip from the call's header fields: frames default to the last key's.
fn new_clip(p: &KeySetParams) -> Clip {
    let last = p.keys.iter().map(|k| k.frame).max().unwrap_or(0);
    Clip::new(DEFAULT_RATE, last.max(1))
}

fn apply_header(clip: &mut Clip, p: &KeySetParams) {
    if let Some(rig) = &p.rig {
        clip.rig = Some(rig.clone());
    }
    if let Some(rate) = p.rate {
        clip.rate = rate;
    }
    if let Some(frames) = p.frames {
        clip.frames = frames;
    }
    if let Some(looping) = p.looping {
        clip.looping = looping;
    }
}

/// Inserts `spec` in frame order, replacing a key on the same frame.
fn set_key(clip: &mut Clip, on: KeyGroup, spec: &KeySpec) {
    let key = Key {
        frame: spec.frame,
        value: spec.value,
        interp: spec.interp.unwrap_or_default(),
        tangent: spec.tangent.unwrap_or_default(),
    };
    put_key(
        group_mut(clip, on).entry(spec.channel.clone()).or_default(),
        key,
    );
}

/// Refuses channels naming controls the clip's rig lacks, when the rig module can say.
pub(crate) fn check_controls(engine: &mut Engine, clip: &Clip) -> Result<(), ApiError> {
    let rig = engine
        .state::<std::sync::Arc<Previews>>()
        .and_then(|p| p.rig().cloned());
    let controls = match (&clip.rig, rig) {
        (Some(reference), Some(rig)) => rig.controls(engine, reference),
        _ => None,
    };
    let problems = match controls {
        Some(controls) => clip.validate_against(controls.iter().map(String::as_str)),
        None => clip.validate(),
    };
    match problems.is_empty() {
        true => Ok(()),
        false => Err(invalid(describe(&problems)).at("/keys")),
    }
}

/// Removes keys in `from..=to` from `channels`; the count, and the channels emptied (removed).
fn delete_keys(
    clip: &mut Clip,
    on: KeyGroup,
    channels: &[String],
    from: u32,
    to: u32,
) -> (u32, Vec<String>) {
    let mut removed = 0;
    let mut emptied = Vec::new();
    let group = group_mut(clip, on);
    for name in channels {
        let Some(keys) = group.get_mut(name) else {
            continue;
        };
        let before = keys.len();
        keys.retain(|k| k.frame < from || k.frame > to);
        removed += count(before - keys.len());
        if keys.is_empty() {
            group.remove(name);
            emptied.push(name.clone());
        }
    }
    (removed, emptied)
}

/// `channel` if the clip keys it (else an error suggesting the nearest), or every channel.
fn chosen(clip: &Clip, on: KeyGroup, channel: Option<&str>) -> Result<Vec<String>, ApiError> {
    let channels = group(clip, on);
    let Some(channel) = channel else {
        return Ok(channels.keys().cloned().collect());
    };
    if channels.contains_key(channel) {
        return Ok(vec![channel.to_owned()]);
    }
    let nearest =
        concordia_core::suggest::did_you_mean(channel, channels.keys().map(String::as_str));
    Err(invalid(format!("the clip has no channel {channel:?}"))
        .suggest(nearest.into_iter().map(|n| format!("did you mean {n:?}?")))
        .at("/channel"))
}

fn report(
    channels: &std::collections::BTreeMap<String, Vec<Key>>,
    curves: &ClipCurves,
    name: &str,
    from: u32,
    to: u32,
    frames: &[f32],
) -> ChannelReport {
    let keyed = &channels[name];
    // A validated clip's channels always make a curve.
    let curve = keys_curve(keyed).ok();
    let keys = keyed
        .iter()
        .filter(|k| (from..=to).contains(&k.frame))
        .copied()
        .collect();
    let samples = frames
        .iter()
        .filter_map(|&frame| {
            let value = curve.as_ref()?.sample(curves.wrap_frame(frame));
            Some(KeySample { frame, value })
        })
        .collect();
    ChannelReport {
        channel: name.to_owned(),
        keys,
        samples,
    }
}

fn check_range(from: u32, to: u32) -> Result<(), ApiError> {
    match from <= to {
        true => Ok(()),
        false => Err(invalid(format!(
            "the range {from}..={to} is empty: `from` must not be after `to`"
        ))
        .at("/from")),
    }
}

/// A clip's problems as `InvalidParams` naming the file, at `pointer`.
pub(crate) fn clip_error(path: &str, problems: &[ClipDiagnostic], pointer: &str) -> ApiError {
    invalid(format!("{path}: {}", describe(problems))).at(pointer.to_owned())
}

pub(crate) fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
