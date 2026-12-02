//! Animation clips for [`super::write_glb_model`]: channels keyed by joint, as glTF animations.

use std::collections::BTreeSet;

use concordia_assets::{ChannelPath, Interpolation};

use crate::error::GenError;

/// One animated property of one joint.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbChannel {
    /// The joint index in the skin.
    pub joint: usize,
    /// Translation, rotation (xyzw) or scale (morph weights are not supported).
    pub path: ChannelPath,
    /// Linear, step or cubic spline (in-tangent, value, out-tangent per key).
    pub interpolation: Interpolation,
    /// Key times in seconds: finite, at least zero and strictly increasing.
    pub times: Vec<f32>,
    /// Flattened key values.
    pub values: Vec<f32>,
}

/// A named clip.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbClip {
    /// Unique clip name (the import's `clip/<name>`).
    pub name: String,
    /// Its channels.
    pub channels: Vec<GlbChannel>,
}

impl GlbChannel {
    /// Floats per key value.
    pub(crate) fn width(&self) -> Result<usize, GenError> {
        match self.path {
            ChannelPath::Translation | ChannelPath::Scale => Ok(3),
            ChannelPath::Rotation => Ok(4),
            ChannelPath::Weights => Err(GenError::invalid(
                "path",
                "Weights channels are not supported (no morph targets)",
            )),
        }
    }

    /// glTF's target path name.
    pub(crate) fn path_name(&self) -> &'static str {
        match self.path {
            ChannelPath::Translation => "translation",
            ChannelPath::Rotation => "rotation",
            ChannelPath::Scale => "scale",
            ChannelPath::Weights => "weights",
        }
    }

    /// glTF's interpolation name.
    pub(crate) fn interpolation_name(&self) -> &'static str {
        match self.interpolation {
            Interpolation::Linear => "LINEAR",
            Interpolation::Step => "STEP",
            Interpolation::CubicSpline => "CUBICSPLINE",
        }
    }

    /// Values per key: one, or three for a cubic spline.
    fn per_key(&self) -> usize {
        match self.interpolation {
            Interpolation::CubicSpline => 3,
            Interpolation::Linear | Interpolation::Step => 1,
        }
    }

    /// Checks the joint, path, times and values against a skin of `joints` joints.
    fn validate(&self, joints: usize) -> Result<(), GenError> {
        if self.joint >= joints {
            return Err(GenError::invalid(
                "joint",
                format!("joint {} of a {joints}-joint skin", self.joint),
            ));
        }
        let width = self.width()?;
        let ordered = self.times.windows(2).all(|w| w[0] < w[1]);
        if self.times.is_empty()
            || !ordered
            || self.times.iter().any(|t| !t.is_finite() || *t < 0.0)
        {
            return Err(GenError::invalid(
                "times",
                "key times must be non-empty, finite, at least 0 and strictly increasing",
            ));
        }
        let want = self.times.len() * width * self.per_key();
        if self.values.len() != want || self.values.iter().any(|v| !v.is_finite()) {
            return Err(GenError::invalid(
                "values",
                format!(
                    "{} values for {} keys; want {want} finite values",
                    self.values.len(),
                    self.times.len()
                ),
            ));
        }
        Ok(())
    }
}

/// Checks every clip against a skin of `joints` joints: unique non-empty names, valid channels.
pub(crate) fn validate(clips: &[GlbClip], joints: usize) -> Result<(), GenError> {
    let mut names = BTreeSet::new();
    for clip in clips {
        if clip.name.is_empty() || !names.insert(clip.name.as_str()) {
            return Err(GenError::invalid(
                "clips",
                format!("the clip name {:?} is empty or repeated", clip.name),
            ));
        }
        if clip.channels.is_empty() {
            return Err(GenError::invalid(
                "clips",
                format!("clip {:?} has no channels", clip.name),
            ));
        }
        for channel in &clip.channels {
            channel.validate(joints)?;
        }
    }
    Ok(())
}
