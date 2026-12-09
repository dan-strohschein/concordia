//! A Godot `Animation` resource's bone tracks (`position_3d`, `rotation_3d`, `scale_3d` on
//! `Skeleton3D:<bone>` paths) sampled at a fixed rate for `.clip.ron`; other tracks are reported.

use std::collections::BTreeMap;

use concordia_interchange::{IxAnimation, IxBoneSamples, IxSampledClip, ReportCategory, Severity};
use glam::DQuat;

use crate::map::value::number;
use crate::map::view::MappedNode;
use crate::map::world::res::Res;
use crate::text::GodotVariant;

/// Rates tried, in order, for one that puts every key on a frame.
const RATES: [u32; 8] = [30, 60, 24, 25, 50, 100, 120, 240];
/// The rate used when no rate puts every key on a frame (reported).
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

/// `anim` (named `name` by its library) as a sampled clip; `None` when it has no bone tracks.
pub(crate) fn sampled(anim: &Res<'_>, name: &str, out: &mut MappedNode) -> Option<IxAnimation> {
    let length = anim.get("length").and_then(number).unwrap_or(1.0).max(0.0);
    let looping = loop_mode(anim, name, out);
    let tracks = tracks(anim, name, out);
    if tracks.is_empty() {
        out.note(
            Severity::Dropped,
            ReportCategory::Animation,
            "libraries",
            "animation",
            format!("animation {name} has no bone tracks; nothing of it is imported"),
        );
        return None;
    }
    let rate = rate(&tracks, length, name, out);
    // A clip shorter than a frame (Godot's RESET is often 0.001 s) holds its pose for one.
    let frames = ((length * f64::from(rate)).round() as u32).max(1);
    let mut bones: BTreeMap<String, IxBoneSamples> = BTreeMap::new();
    for t in &tracks {
        let samples = (0..=frames).map(|f| value_at(t, f64::from(f) / f64::from(rate)));
        let bone = bones.entry(t.bone.clone()).or_default();
        match t.part {
            Part::Position => bone.translation = samples.map(vec3).collect(),
            Part::Scale => bone.scale = samples.map(vec3).collect(),
            Part::Rotation => bone.rotation = samples.map(quat).collect(),
        }
    }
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
        }),
    })
}

fn loop_mode(anim: &Res<'_>, name: &str, out: &mut MappedNode) -> bool {
    match anim
        .get("loop_mode")
        .and_then(GodotVariant::as_int)
        .unwrap_or(LOOP_NONE)
    {
        LOOP_NONE => false,
        LOOP_LINEAR => true,
        _ => {
            out.note(
                Severity::Approximated,
                ReportCategory::Animation,
                "libraries",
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

/// The animation's bone tracks, in track order; other tracks are reported.
fn tracks(anim: &Res<'_>, name: &str, out: &mut MappedNode) -> Vec<Keys> {
    let mut found = Vec::new();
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
        let (Some(part), Some((_, bone))) = (Part::of(kind), path.split_once(':')) else {
            report(
                Severity::Dropped,
                format!(
                    "{name}: track {i} ({kind} on {path:?}) is not a bone transform track; \
                     only skeleton bone tracks become clip data; planned: property tracks \
                     (M21 21.20)"
                ),
            );
            continue;
        };
        let interp = anim
            .get(&key("interp"))
            .and_then(GodotVariant::as_int)
            .unwrap_or(INTERPOLATION_LINEAR);
        if interp != INTERPOLATION_LINEAR && interp != INTERPOLATION_NEAREST {
            report(
                Severity::Approximated,
                format!(
                    "{name}: track {i} ({path}) uses cubic interpolation; it is sampled linearly"
                ),
            );
        }
        match keys(anim.get(&key("keys")), part) {
            Some((times, values)) => found.push(Keys {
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
    }
    found
}

/// `[time, transition, values…]` per key, as times and values; `None` if malformed or empty.
fn keys(value: Option<&GodotVariant>, part: Part) -> Option<(Vec<f64>, Vec<Vec<f64>>)> {
    let flat: Vec<f64> = match value? {
        GodotVariant::PackedFloat32Array(v) => v.iter().map(|f| f64::from(*f)).collect(),
        GodotVariant::PackedFloat64Array(v) => v.clone(),
        _ => return None,
    };
    let stride = 2 + part.width();
    if flat.is_empty() || !flat.len().is_multiple_of(stride) || flat.iter().any(|v| !v.is_finite())
    {
        return None;
    }
    let zero_rotation = |key: &[f64]| key[2..].iter().map(|c| c * c).sum::<f64>() < 1e-12;
    if part == Part::Rotation && flat.chunks(stride).any(zero_rotation) {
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

/// The first of [`RATES`] that puts every key and the length on a frame, else the fallback.
fn rate(tracks: &[Keys], length: f64, name: &str, out: &mut MappedNode) -> u32 {
    let on = |rate: u32, t: f64| {
        let f = t * f64::from(rate);
        (f - f.round()).abs() / f64::from(rate) < ON_FRAME
    };
    let fits =
        |rate: u32| on(rate, length) && tracks.iter().flat_map(|t| &t.times).all(|t| on(rate, *t));
    RATES.into_iter().find(|r| fits(*r)).unwrap_or_else(|| {
        out.note(
            Severity::Approximated,
            ReportCategory::Animation,
            "libraries",
            "sample_rate",
            format!("animation {name}: no common rate puts every key on a frame; sampled at {FALLBACK_RATE}/s"),
        );
        FALLBACK_RATE
    })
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
