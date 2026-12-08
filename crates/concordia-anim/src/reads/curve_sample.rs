//! `anim.curve_sample` (M20 20.7): keys sampled the way playback samples them, so the curve
//! editor draws the engine's Hermite curves instead of re-implementing them.

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::clip_text::{Key, keys_curve};
use crate::key_methods::invalid;

/// The most frames one call samples.
pub const MAX_CURVE_SAMPLES: usize = 65_536;

/// Sample control-curve keys at frames, exactly as playback does (the curve editor draws with it). Keys need not be saved: pass the keys being edited.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimCurveSample;

/// `anim.curve_sample` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct CurveSampleParams {
    /// The keys, in frame order (at least one).
    pub keys: Vec<Key>,
    /// The (fractional) frames to sample at, at most 65,536.
    pub frames: Vec<f32>,
}

/// `anim.curve_sample` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct CurveSampleResult {
    /// The value at each frame (held before the first key and after the last).
    pub values: Vec<f32>,
}

impl Method for AnimCurveSample {
    const NAME: &'static str = "anim.curve_sample";
    const MUTATES: bool = false;
    type Params = CurveSampleParams;
    type Result = CurveSampleResult;

    fn call(
        _: &mut Engine,
        _: &CallCtx,
        p: CurveSampleParams,
    ) -> Result<CurveSampleResult, ApiError> {
        if p.frames.len() > MAX_CURVE_SAMPLES {
            return Err(invalid(format!(
                "{} frames asked for; at most {MAX_CURVE_SAMPLES} a call",
                p.frames.len()
            ))
            .at("/frames"));
        }
        if let Some(i) = p.frames.iter().position(|f| !f.is_finite()) {
            return Err(invalid("frames must be finite numbers").at(format!("/frames/{i}")));
        }
        if p.keys.is_empty() {
            return Err(invalid("a curve needs at least one key").at("/keys"));
        }
        let curve = keys_curve(&p.keys).map_err(|e| invalid(e.to_string()).at("/keys"))?;
        Ok(CurveSampleResult {
            values: p.frames.iter().map(|f| curve.sample(*f)).collect(),
        })
    }
}
