//! Clip diagnostics: every problem, each with a JSON Pointer and a fix when one is likely.

use std::fmt;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::channel::ChannelName;
use super::{BoneTrack, CLIP_VERSION, Clip, Key};
use crate::curve::Tangent;

/// What kind of problem a diagnostic reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ClipDiagnosticKind {
    /// The file's syntax, fields or types.
    Schema,
    /// The version, rate, length or rig.
    Header,
    /// A channel name that isn't `<control>.<field>[.<axis>]`.
    ChannelName,
    /// A channel keying a control the rig doesn't have.
    UnknownControl,
    /// A key out of order, outside the clip or not finite.
    Key,
    /// A bone track with the wrong number of samples or a bad sample.
    Bones,
    /// An event with no name, out of order or outside the clip.
    Event,
    /// The clip can't be baked (no baker, or the baker failed).
    Bake,
}

/// One problem in a clip: where (a JSON Pointer), what, and how to fix it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct ClipDiagnostic {
    /// The check that found it.
    pub kind: ClipDiagnosticKind,
    /// RFC 6901 JSON Pointer to the offending value (`""` is the root).
    pub path: String,
    /// What is wrong.
    pub message: String,
    /// How to fix it, when there is a likely fix.
    pub suggestion: Option<String>,
}

impl ClipDiagnostic {
    /// A diagnostic with no suggestion.
    pub fn new(
        kind: ClipDiagnosticKind,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            path: path.into(),
            message: message.into(),
            suggestion: None,
        }
    }

    /// The same diagnostic with `suggestion`.
    pub fn suggesting(mut self, suggestion: Option<String>) -> Self {
        self.suggestion = suggestion;
        self
    }
}

impl fmt::Display for ClipDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)?;
        match &self.suggestion {
            Some(fix) => write!(f, " (try {fix:?})"),
            None => Ok(()),
        }
    }
}

/// Every diagnostic on one line, separated by `; `.
pub fn describe(problems: &[ClipDiagnostic]) -> String {
    let lines: Vec<String> = problems.iter().map(ToString::to_string).collect();
    lines.join("; ")
}

/// `out` sorted by path (stable, so one path's problems keep their order).
pub(super) fn sorted(mut out: Vec<ClipDiagnostic>) -> Vec<ClipDiagnostic> {
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Every rig-independent problem in `clip`, sorted by path.
pub(super) fn clip(clip: &Clip) -> Vec<ClipDiagnostic> {
    let mut out = Vec::new();
    header(clip, &mut out);
    for (name, keys) in &clip.curves {
        curve(clip.frames, name, keys, &mut out);
    }
    for (name, track) in &clip.bones {
        bone(clip.frames, name, track, &mut out);
    }
    for (name, frames) in &clip.events {
        event(clip.frames, name, frames, &mut out);
    }
    sorted(out)
}

/// Channels whose control isn't one of `controls`, with the nearest control's channel as the fix.
pub(super) fn controls(clip: &Clip, controls: &[&str]) -> Vec<ClipDiagnostic> {
    clip.curves
        .keys()
        .filter_map(|name| Some((name, ChannelName::parse(name).ok()?)))
        .filter(|(_, channel)| !controls.contains(&channel.control.as_str()))
        .map(|(name, channel)| unknown_control(name, &channel, controls))
        .collect()
}

fn unknown_control(name: &str, channel: &ChannelName, controls: &[&str]) -> ClipDiagnostic {
    let nearest = concordia_core::suggest::did_you_mean(&channel.control, controls.iter().copied());
    let fix = nearest.first().map(|control| {
        let mut fixed = channel.clone();
        fixed.control = (*control).to_owned();
        fixed.to_string()
    });
    ClipDiagnostic::new(
        ClipDiagnosticKind::UnknownControl,
        pointer(&["curves", name]),
        format!(
            "channel {name:?} keys control {:?}, which the rig doesn't have",
            channel.control
        ),
    )
    .suggesting(fix)
}

fn header(clip: &Clip, out: &mut Vec<ClipDiagnostic>) {
    let mut add = |path: &str, message: String, fix: Option<String>| {
        out.push(ClipDiagnostic::new(ClipDiagnosticKind::Header, path, message).suggesting(fix));
    };
    if clip.version != CLIP_VERSION {
        add(
            "/version",
            format!(
                "version {} isn't supported; this build reads {CLIP_VERSION}",
                clip.version
            ),
            Some(CLIP_VERSION.to_string()),
        );
    }
    if clip.rate == 0 {
        add(
            "/rate",
            "the rate must be at least 1 frame per second".to_owned(),
            Some("30".to_owned()),
        );
    }
    if clip.frames == 0 {
        add(
            "/frames",
            "a clip needs at least one frame".to_owned(),
            None,
        );
    }
    if !clip.curves.is_empty() && clip.rig.is_none() {
        add(
            "/rig",
            "control curves need the rig whose controls they key".to_owned(),
            Some("Some(\"asset:<the rig's id>\")".to_owned()),
        );
    }
}

fn curve(frames: u32, name: &str, keys: &[Key], out: &mut Vec<ClipDiagnostic>) {
    if let Err(e) = ChannelName::parse(name) {
        out.push(
            ClipDiagnostic::new(
                ClipDiagnosticKind::ChannelName,
                pointer(&["curves", name]),
                e.message,
            )
            .suggesting(e.suggestion),
        );
    }
    if keys.is_empty() {
        out.push(key_error(
            name,
            None,
            "",
            "a channel needs at least one key".to_owned(),
        ));
    }
    for (i, key) in keys.iter().enumerate() {
        if key.frame > frames {
            let message = format!("frame {} is past the clip's last frame {frames}", key.frame);
            out.push(key_error(name, Some(i), "frame", message));
        }
        if i > 0 && key.frame <= keys[i - 1].frame {
            let message = format!(
                "frame {} is not after the previous key's {}",
                key.frame,
                keys[i - 1].frame
            );
            out.push(key_error(name, Some(i), "frame", message));
        }
        if !key.value.is_finite() {
            out.push(key_error(
                name,
                Some(i),
                "value",
                format!("{} is not finite", key.value),
            ));
        }
        if let Tangent::User(a, b) = key.tangent
            && !(a.is_finite() && b.is_finite())
        {
            out.push(key_error(
                name,
                Some(i),
                "tangent",
                "slopes must be finite".to_owned(),
            ));
        }
    }
}

fn key_error(channel: &str, index: Option<usize>, field: &str, message: String) -> ClipDiagnostic {
    let index = index.map(|i| i.to_string());
    let parts: Vec<&str> = ["curves", channel]
        .into_iter()
        .chain(index.as_deref())
        .chain((!field.is_empty()).then_some(field))
        .collect();
    ClipDiagnostic::new(ClipDiagnosticKind::Key, pointer(&parts), message)
}

fn bone(frames: u32, name: &str, track: &BoneTrack, out: &mut Vec<ClipDiagnostic>) {
    if name.is_empty() {
        out.push(ClipDiagnostic::new(
            ClipDiagnosticKind::Bones,
            pointer(&["bones", name]),
            "a bone track needs a bone name",
        ));
    }
    let parts: [(&str, Vec<&[f32]>); 3] = [
        (
            "translation",
            track.translation.iter().map(|v| v.as_slice()).collect(),
        ),
        (
            "rotation",
            track.rotation.iter().map(|v| v.as_slice()).collect(),
        ),
        ("scale", track.scale.iter().map(|v| v.as_slice()).collect()),
    ];
    for (part, samples) in parts {
        samples_of(frames, name, part, &samples, out);
    }
}

fn samples_of(
    frames: u32,
    bone: &str,
    part: &str,
    samples: &[&[f32]],
    out: &mut Vec<ClipDiagnostic>,
) {
    let expected = frames as usize + 1;
    if !samples.is_empty() && samples.len() != expected {
        out.push(ClipDiagnostic::new(
            ClipDiagnosticKind::Bones,
            pointer(&["bones", bone, part]),
            format!(
                "{} samples, expected one per frame 0..={frames} ({expected}), or none",
                samples.len()
            ),
        ));
    }
    for (i, sample) in samples.iter().enumerate() {
        let problem = if sample.iter().any(|v| !v.is_finite()) {
            Some("a sample is not finite")
        } else if part == "rotation" && sample.iter().all(|v| *v == 0.0) {
            Some("a rotation is zero (not a rotation)")
        } else {
            None
        };
        if let Some(problem) = problem {
            let index = i.to_string();
            out.push(ClipDiagnostic::new(
                ClipDiagnosticKind::Bones,
                pointer(&["bones", bone, part, &index]),
                problem,
            ));
        }
    }
}

fn event(frames: u32, name: &str, at: &[u32], out: &mut Vec<ClipDiagnostic>) {
    if name.is_empty() {
        out.push(ClipDiagnostic::new(
            ClipDiagnosticKind::Event,
            pointer(&["events", name]),
            "an event needs a name",
        ));
    }
    for (i, frame) in at.iter().enumerate() {
        let index = i.to_string();
        let path = pointer(&["events", name, &index]);
        if *frame > frames {
            let message =
                format!("event {name:?} at frame {frame} is past the clip's last frame {frames}");
            out.push(ClipDiagnostic::new(
                ClipDiagnosticKind::Event,
                path.clone(),
                message,
            ));
        }
        if i > 0 && *frame <= at[i - 1] {
            let message = format!(
                "event {name:?} frames must increase ({} then {frame})",
                at[i - 1]
            );
            out.push(ClipDiagnostic::new(
                ClipDiagnosticKind::Event,
                path,
                message,
            ));
        }
    }
}

/// An RFC 6901 JSON Pointer from unescaped tokens.
pub(super) fn pointer(tokens: &[&str]) -> String {
    tokens
        .iter()
        .map(|t| format!("/{}", t.replace('~', "~0").replace('/', "~1")))
        .collect()
}
