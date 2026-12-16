//! Sampling a clip's control curves at clip times.

use std::collections::BTreeMap;

use super::validate::{ClipDiagnostic, ClipDiagnosticKind, pointer};
use super::{Clip, Key};
use crate::curve::{Curve, CurveKey};

/// A valid clip's control channels as curves over frames, ready to sample.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipCurves {
    rate: f32,
    frames: f32,
    looping: bool,
    curves: BTreeMap<String, Curve>,
}

impl ClipCurves {
    /// The curves of `clip`, or its problems.
    pub fn new(clip: &Clip) -> Result<Self, Vec<ClipDiagnostic>> {
        let problems = clip.validate();
        if !problems.is_empty() {
            return Err(problems);
        }
        let curves = clip
            .curves
            .iter()
            .map(|(name, keys)| Ok((name.clone(), curve(name, keys)?)))
            .collect::<Result<_, ClipDiagnostic>>()
            .map_err(|e| vec![e])?;
        Ok(Self {
            rate: clip.rate as f32,
            frames: clip.frames as f32,
            looping: clip.looping,
            curves,
        })
    }

    /// The channel names, sorted.
    pub fn channels(&self) -> impl Iterator<Item = &str> {
        self.curves.keys().map(String::as_str)
    }

    /// The frame at `seconds`: wrapped into `0..frames` when looping (the end is frame 0),
    /// else clamped to `0..=frames`; 0 for a non-finite time.
    pub fn frame_at(&self, seconds: f32) -> f32 {
        self.wrap_frame(seconds * self.rate)
    }

    /// `frame` wrapped into `0..frames` when looping (the end is frame 0), else clamped to
    /// `0..=frames`; 0 when not finite. Playback and `anim.key_get` both sample through it.
    pub fn wrap_frame(&self, frame: f32) -> f32 {
        if !frame.is_finite() {
            return 0.0;
        }
        if self.looping {
            frame.rem_euclid(self.frames)
        } else {
            frame.clamp(0.0, self.frames)
        }
    }

    /// Length in seconds.
    pub fn duration(&self) -> f32 {
        self.frames / self.rate
    }

    /// `channel`'s value at `seconds`, or `None` for a channel the clip doesn't key.
    pub fn sample(&self, channel: &str, seconds: f32) -> Option<f32> {
        self.sample_frame(channel, self.frame_at(seconds))
    }

    /// `channel`'s value at a (fractional) `frame`, held outside its keys.
    pub fn sample_frame(&self, channel: &str, frame: f32) -> Option<f32> {
        self.curves.get(channel).map(|c| c.sample(frame))
    }
}

/// Keys as a curve over frames, as playback samples them (frames past 2^24 may collide as `f32`).
pub fn keys_curve(keys: &[Key]) -> Result<Curve, crate::curve::CurveError> {
    Curve::new(
        keys.iter()
            .map(|k| CurveKey {
                x: k.frame as f32,
                value: k.value,
                interp: k.interp,
                tangent: k.tangent,
            })
            .collect(),
    )
}

/// A validated channel's keys as a curve over frames.
fn curve(name: &str, keys: &[Key]) -> Result<Curve, ClipDiagnostic> {
    keys_curve(keys).map_err(|e| {
        ClipDiagnostic::new(
            ClipDiagnosticKind::Key,
            pointer(&["curves", name]),
            e.to_string(),
        )
    })
}
