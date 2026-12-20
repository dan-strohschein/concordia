//! A Godot `Animation` resource's bone tracks (`position_3d`, `rotation_3d`, `scale_3d` on
//! `Skeleton3D:<bone>` paths) sampled at a fixed rate for `.clip.ron` when one puts every key on
//! a frame, else kept at their source keys (M21 21.88), and its value and node transform tracks
//! as property tracks (`property`, M21 21.20); other tracks are reported.

use std::collections::BTreeMap;

use concordia_interchange::{
    IxAnimation, IxBoneSamples, IxKeyedBone, IxPartKeys, IxPropertyTrack, IxSampledClip,
    ReportCategory, Severity,
};
use glam::DQuat;

use super::property::{Timing, Track, TrackRoot, property_track};
use crate::map::value::number;
use crate::map::view::MappedNode;
use crate::map::world::res::Res;
use crate::text::GodotVariant;

/// Rates tried, in order, for one that puts every key on a frame.
const RATES: [u32; 8] = [30, 60, 24, 25, 50, 100, 120, 240];
/// The frame rate of a clip kept at its source keys (its frames time only its length).
const FALLBACK_RATE: u32 = 60;
/// How close to a frame a key must be to count as on it, in seconds.
const ON_FRAME: f64 = 1e-5;
/// `Animation.InterpolationType`.
const INTERPOLATION_NEAREST: i64 = 0;
const INTERPOLATION_LINEAR: i64 = 1;
/// `Animation.LoopMode`.
const LOOP_NONE: i64 = 0;
const LOOP_LINEAR: i64 = 1;

/// One bone track's keys: times and values (3 or 4 per key).
#[derive(Debug, Clone, PartialEq)]
struct Keys {
    bone: String,
    part: Part,
    times: Vec<f64>,
    values: Vec<Vec<f64>>,
    nearest: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Position,
    Rotation,
    Scale,
}

impl Part {
    fn of(kind: &str) -> Option<Self> {
        match kind {
            "position_3d" => Some(Self::Position),
            "rotation_3d" => Some(Self::Rotation),
            "scale_3d" => Some(Self::Scale),
            _ => None,
        }
    }

    fn width(self) -> usize {
        match self {
            Self::Rotation => 4,
            Self::Position | Self::Scale => 3,
        }
    }
}

/// `anim` (named `name` by its library) as a sampled clip, its non-bone tracks resolved from
/// `root`; `None` when it has no track the engine can play.
pub(crate) fn sampled(
    anim: &Res<'_>,
    name: &str,
    root: &TrackRoot<'_, '_>,
    out: &mut MappedNode,
) -> Option<IxAnimation> {
    let length = anim.get("length").and_then(number).unwrap_or(1.0).max(0.0);
    let looping = loop_mode(anim, name, out);
    let timing = Timing { length, looping };
    let (tracks, properties) = tracks(anim, name, timing, root, out);
    if tracks.is_empty() && properties.is_empty() {
        out.note(
            Severity::Dropped,
            ReportCategory::Animation,
            "libraries",
            "animation",
            format!(
                "animation {name} has no bone, value or node transform track the engine can \
                 play; nothing of it is imported"
            ),
        );
        return None;
    }
    // Sampling is exact only when every key and the length sit on frames and nothing steps
    // between keys; otherwise the keys are kept and the clip carries its own length.
    let sampled_rate = rate(&tracks, length).filter(|_| !tracks.iter().any(|t| t.nearest));
    let rate = sampled_rate.unwrap_or(FALLBACK_RATE);
    let at_rate = length * f64::from(rate);
    // A clip shorter than a frame (Godot's RESET is often 0.001 s) still has one.
    let frames = match sampled_rate {
        Some(_) => at_rate.round() as u32,
        None => (at_rate - ON_FRAME).ceil() as u32,
    }
    .max(1);
    let (bones, keyed) = match sampled_rate {
        Some(_) => (sample(&tracks, rate, frames), BTreeMap::new()),
        None => (BTreeMap::new(), keep_keys(&tracks)),
    };
    Some(IxAnimation {
        id: anim.id(),
        name: name.to_owned(),
        source: None,
        duration_s: length,
        looping,
        sampled: Some(IxSampledClip {
            rate,
            frames,
            bones,
            properties,
            keyed,
        }),
    })
}

fn loop_mode(anim: &Res<'_>, name: &str, out: &mut MappedNode) -> bool {
    written_loop(anim, name, "libraries", out).unwrap_or(false)
}

/// The loop flag `anim`'s `loop_mode` writes (`None`: unwritten); ping-pong loops forward,
/// reported at `property`.
pub(crate) fn written_loop(
    anim: &Res<'_>,
    name: &str,
    property: &str,
    out: &mut MappedNode,
) -> Option<bool> {
    let mode = anim.get("loop_mode").and_then(GodotVariant::as_int)?;
    Some(loop_flag(mode, name, property, out))
}

/// Godot's `Animation.LoopMode` as the engine's loop flag (AnimSequence `bLoop`): none, linear,
/// and ping-pong looped forward (reported at `property`).
pub(crate) fn loop_flag(mode: i64, name: &str, property: &str, out: &mut MappedNode) -> bool {
    match mode {
        LOOP_NONE => false,
        LOOP_LINEAR => true,
        _ => {
            out.note(
                Severity::Approximated,
                ReportCategory::Animation,
                property,
                "loop_mode",
                format!("animation {name} ping-pongs; the clip loops forward"),
            );
            true
        }
    }
}

/// The nodes `anim`'s enabled bone tracks name (`<node>:<bone>`), as written.
pub(crate) fn bone_track_nodes(anim: &Res<'_>) -> Vec<String> {
    let mut nodes = Vec::new();
    for i in 0.. {
        let key = |k: &str| format!("tracks/{i}/{k}");
        let Some(kind) = anim.get(&key("type")).and_then(GodotVariant::as_str) else {
            break;
        };
        let enabled = anim.get(&key("enabled")) != Some(&GodotVariant::Bool(false));
        if let (true, Some(_), Some(GodotVariant::NodePath(p))) =
            (enabled, Part::of(kind), anim.get(&key("path")))
            && let Some((node, _)) = p.split_once(':')
        {
            nodes.push(node.to_owned());
        }
    }
    nodes
}

/// The animation's bone tracks and property tracks, in track order; other tracks are reported.
fn tracks(
    anim: &Res<'_>,
    name: &str,
    timing: Timing,
    root: &TrackRoot<'_, '_>,
    out: &mut MappedNode,
) -> (Vec<Keys>, Vec<IxPropertyTrack>) {
    let mut bones = Vec::new();
    let mut properties = Vec::new();
    let mut params = Vec::new();
    let mut absent: Vec<String> = Vec::new();
    for i in 0.. {
        let key = |k: &str| format!("tracks/{i}/{k}");
        let Some(kind) = anim.get(&key("type")).and_then(GodotVariant::as_str) else {
            break;
        };
        let path = match anim.get(&key("path")) {
            Some(GodotVariant::NodePath(p)) => p.as_str(),
            _ => "",
        };
        let mut report = |severity, message: String| {
            out.note(
                severity,
                ReportCategory::Animation,
                "libraries",
                "track",
                message,
            );
        };
        if anim.get(&key("enabled")) == Some(&GodotVariant::Bool(false)) {
            report(
                Severity::Info,
                format!("{name}: disabled track {i} ({path}) is skipped"),
            );
            continue;
        }
        let interp = anim
            .get(&key("interp"))
            .and_then(GodotVariant::as_int)
            .unwrap_or(INTERPOLATION_LINEAR);
        if let (Some(part), Some((_, bone))) = (Part::of(kind), path.split_once(':')) {
            if interp != INTERPOLATION_LINEAR && interp != INTERPOLATION_NEAREST {
                report(
                    Severity::Approximated,
                    format!(
                        "{name}: track {i} ({path}) uses cubic interpolation; it plays linearly"
                    ),
                );
            }
            match keys(anim.get(&key("keys")), part) {
                Some((times, values)) => bones.push(Keys {
                    bone: bone.to_owned(),
                    part,
                    times,
                    values,
                    nearest: interp == INTERPOLATION_NEAREST,
                }),
                None => report(
                    Severity::Dropped,
                    format!("{name}: track {i} ({path}) has keys the import can't read"),
                ),
            }
            continue;
        }
        if let Some(why) = unplayable(kind, anim.get(&key("keys"))) {
            report(
                why.0,
                format!("{name}: track {i} ({kind} on {path:?}) {}", why.1),
            );
            continue;
        }
        let track = Track {
            kind,
            path,
            interp,
            loop_wrap: anim.get(&key("loop_wrap")) != Some(&GodotVariant::Bool(false)),
            keys: anim.get(&key("keys")),
        };
        match property_track(&track, timing, root) {
            Ok(mapped) => {
                if mapped.absent && !absent.contains(&mapped.track.node) {
                    absent.push(mapped.track.node.clone());
                }
                for note in mapped.notes {
                    report(
                        Severity::Approximated,
                        format!("{name}: track {i} ({kind} on {path:?}): {note}"),
                    );
                }
                if let Some(info) = mapped.info {
                    report(
                        Severity::Info,
                        format!("{name}: track {i} ({kind} on {path:?}): {info}"),
                    );
                }
                params.extend(mapped.param);
                properties.push(mapped.track);
            }
            Err((severity, why)) => report(
                severity,
                format!("{name}: track {i} ({kind} on {path:?}) is not imported: {why}"),
            ),
        }
    }
    out.animated_params.append(&mut params);
    if !absent.is_empty() && !root.reported_by_instanced_scene() {
        out.note(
            Severity::Info,
            ReportCategory::Animation,
            "libraries",
            "track",
            absent_message(name, &absent),
        );
    }
    (bones, properties)
}

/// How many absent node names an entry lists.
const LISTED: usize = 3;

/// One entry for clip `name`'s tracks on nodes the player's root_node doesn't have.
fn absent_message(name: &str, absent: &[String]) -> String {
    let mut listed: Vec<String> = absent
        .iter()
        .take(LISTED)
        .map(|n| format!("{n:?}"))
        .collect();
    if absent.len() > LISTED {
        listed.push(format!("{} more", absent.len() - LISTED));
    }
    format!(
        "{name}: tracks on {} node(s) the player's root_node doesn't have ({}) are kept and \
         resolve by name when the clip plays, as Godot's do (nodes a script adds, or a clip \
         this player never plays)",
        absent.len(),
        listed.join(", ")
    )
}

/// Why a track of `kind` is not a property track (method calls, audio, nested animations,
/// bezier curves, blend shapes, expressions), with its severity.
fn unplayable(kind: &str, keys: Option<&GodotVariant>) -> Option<(Severity, String)> {
    let methods = || {
        let names: Vec<&str> = keys
            .and_then(|k| k.get("values"))
            .and_then(GodotVariant::as_array)
            .map(|calls| {
                calls
                    .iter()
                    .filter_map(|c| c.get("method").and_then(GodotVariant::as_str))
                    .collect()
            })
            .unwrap_or_default();
        names.join(", ")
    };
    match kind {
        "value" | "position_3d" | "rotation_3d" | "scale_3d" => None,
        "method" => Some((
            Severity::NeedsAgent,
            format!(
                "calls methods ({}); method-call tracks don't import: port the calls as clip \
                 events or script",
                methods()
            ),
        )),
        "audio" => Some((
            Severity::Dropped,
            "plays audio; audio tracks don't import (play the sounds from clip events)".to_owned(),
        )),
        "animation" => Some((
            Severity::Dropped,
            "plays other animations; animation-playback tracks don't import".to_owned(),
        )),
        "bezier" => Some((
            Severity::Dropped,
            "is a bezier curve; bezier tracks don't import yet (key it as a value track)"
                .to_owned(),
        )),
        "blend_shape" => Some((
            Severity::Dropped,
            "keys a blend shape; blend-shape tracks don't import".to_owned(),
        )),
        other => Some((
            Severity::Dropped,
            format!("is a {other} track, which doesn't import"),
        )),
    }
}

/// A bone track's keys ([`packed_keys`] of its part's width).
fn keys(value: Option<&GodotVariant>, part: Part) -> Option<(Vec<f64>, Vec<Vec<f64>>)> {
    packed_keys(value, part.width())
}

/// `[time, transition, values…]` per key (`width` values; four are a rotation, never zero), as
/// times and values; `None` if malformed or empty.
pub(super) fn packed_keys(
    value: Option<&GodotVariant>,
    width: usize,
) -> Option<(Vec<f64>, Vec<Vec<f64>>)> {
    let flat: Vec<f64> = match value? {
        GodotVariant::PackedFloat32Array(v) => v.iter().map(|f| f64::from(*f)).collect(),
        GodotVariant::PackedFloat64Array(v) => v.clone(),
        _ => return None,
    };
    let stride = 2 + width;
    if flat.is_empty() || !flat.len().is_multiple_of(stride) || flat.iter().any(|v| !v.is_finite())
    {
        return None;
    }
    let zero_rotation = |key: &[f64]| key[2..].iter().map(|c| c * c).sum::<f64>() < 1e-12;
    if width == 4 && flat.chunks(stride).any(zero_rotation) {
        return None;
    }
    let mut times = Vec::new();
    let mut values = Vec::new();
    for key in flat.chunks(stride) {
        if times.last().is_some_and(|t| key[0] < *t) {
            return None;
        }
        times.push(key[0]);
        values.push(key[2..].to_vec());
    }
    Some((times, values))
}

/// The first of [`RATES`] that puts every key and the length on a frame, if one does.
fn rate(tracks: &[Keys], length: f64) -> Option<u32> {
    let on = |rate: u32, t: f64| {
        let f = t * f64::from(rate);
        (f - f.round()).abs() / f64::from(rate) < ON_FRAME
    };
    let fits =
        |rate: u32| on(rate, length) && tracks.iter().flat_map(|t| &t.times).all(|t| on(rate, *t));
    RATES.into_iter().find(|r| fits(*r))
}

/// Each bone's tracks sampled at every frame `0..=frames` at `rate` (every key on a frame).
fn sample(tracks: &[Keys], rate: u32, frames: u32) -> BTreeMap<String, IxBoneSamples> {
    let mut bones: BTreeMap<String, IxBoneSamples> = BTreeMap::new();
    for t in tracks {
        let samples = (0..=frames).map(|f| value_at(t, f64::from(f) / f64::from(rate)));
        let bone = bones.entry(t.bone.clone()).or_default();
        match t.part {
            Part::Position => bone.translation = samples.map(vec3).collect(),
            Part::Scale => bone.scale = samples.map(vec3).collect(),
            Part::Rotation => bone.rotation = samples.map(quat).collect(),
        }
    }
    bones
}

/// Each bone's tracks at their source keys and interpolation (Unreal keeps no such curve; the
/// engine plays them as keyed channels, Godot's own timing).
fn keep_keys(tracks: &[Keys]) -> BTreeMap<String, IxKeyedBone> {
    let mut bones: BTreeMap<String, IxKeyedBone> = BTreeMap::new();
    for t in tracks {
        let bone = bones.entry(t.bone.clone()).or_default();
        let (times, values) = distinct(&t.times, &t.values);
        let keys = IxPartKeys {
            times,
            step: t.nearest,
        };
        let values = values.into_iter();
        match t.part {
            Part::Position => {
                bone.values.translation = values.map(vec3).collect();
                bone.translation = keys;
            }
            Part::Scale => {
                bone.values.scale = values.map(vec3).collect();
                bone.scale = keys;
            }
            Part::Rotation => {
                bone.values.rotation = values.map(quat).collect();
                bone.rotation = keys;
            }
        }
    }
    bones
}

/// How far before a later key at the same time the first of them moves, at most, in seconds.
const STACKED: f64 = 1e-4;

/// Keys at strictly increasing times: where several share a time (Godot plays the first while
/// approaching it and the last from it on), the first moves just before it and the middle ones
/// go.
fn distinct(times: &[f64], values: &[Vec<f64>]) -> (Vec<f64>, Vec<Vec<f64>>) {
    let mut out_t: Vec<f64> = Vec::with_capacity(times.len());
    let mut out_v: Vec<Vec<f64>> = Vec::with_capacity(values.len());
    let mut i = 0;
    while i < times.len() {
        let run = times[i..].iter().take_while(|t| **t == times[i]).count();
        let before = out_t.last().copied();
        let room = before.map_or(times[i], |b| (times[i] - b) / 2.0);
        if run > 1 && room > 0.0 {
            out_t.push(times[i] - room.min(STACKED));
            out_v.push(values[i].clone());
        }
        out_t.push(times[i]);
        out_v.push(values[i + run - 1].clone());
        i += run;
    }
    (out_t, out_v)
}

/// The track's value at `t`, holding the ends (linear, or the key before for nearest).
fn value_at(k: &Keys, t: f64) -> Vec<f64> {
    let after = k.times.partition_point(|x| *x <= t);
    if after == 0 {
        return k.values[0].clone();
    }
    if after == k.times.len() {
        return k.values[after - 1].clone();
    }
    let (t0, t1) = (k.times[after - 1], k.times[after]);
    let (a, b) = (&k.values[after - 1], &k.values[after]);
    if k.nearest || t1 <= t0 {
        return a.clone();
    }
    let s = (t - t0) / (t1 - t0);
    match k.part {
        Part::Rotation => unit(a).slerp(unit(b), s).to_array().to_vec(),
        _ => a.iter().zip(b).map(|(x, y)| x + (y - x) * s).collect(),
    }
}

fn vec3(v: Vec<f64>) -> [f64; 3] {
    [v[0], v[1], v[2]]
}

/// A unit quaternion (Godot requires normalized keys; unnormalized ones are normalized).
fn quat(v: Vec<f64>) -> [f64; 4] {
    unit(&v).to_array()
}

fn unit(v: &[f64]) -> DQuat {
    DQuat::from_xyzw(v[0], v[1], v[2], v[3]).normalize()
}
