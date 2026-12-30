//! `ai.curve_sample` (M23b 23b.3): a score curve's values, so an editor draws the engine's curve
//! instead of working out its own.

use std::collections::BTreeMap;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_graph::Literal;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::Curve;
use crate::behavior_graph::curve_of;

/// The most points one call samples.
pub const MAX_CURVE_SAMPLES: usize = 4096;

/// Sample a score curve exactly as scoring does. Give a position query's `curve`, or the `node` of
/// a brain's `utility.` curve; neither needs to be saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiCurveSample;

/// A brain's curve node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.CurveNode")]
#[serde(deny_unknown_fields)]
pub struct CurveNode {
    /// `utility.linear`, `polynomial`, `logistic`, `logit` or `piecewise`.
    pub op: String,
    /// The constants on its pins.
    #[serde(default)]
    pub inputs: BTreeMap<String, Literal>,
}

/// Parameters of `ai.curve_sample`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AiCurveSampleParams {
    /// A curve as a position query holds it.
    pub curve: Option<Curve>,
    /// A curve as a brain holds it.
    pub node: Option<CurveNode>,
    /// Where to sample, normally from 0 to 1 (at most 4096).
    pub at: Vec<f32>,
}

/// Result of `ai.curve_sample`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiCurveSampleResult {
    /// The curve, its defaults written out.
    pub curve: Curve,
    /// Its value at each place, from 0 to 1.
    pub values: Vec<f32>,
}

impl Method for AiCurveSample {
    const NAME: &'static str = "ai.curve_sample";
    const MUTATES: bool = false;
    type Params = AiCurveSampleParams;
    type Result = AiCurveSampleResult;

    fn call(
        _: &mut Engine,
        _: &CallCtx,
        p: AiCurveSampleParams,
    ) -> Result<AiCurveSampleResult, ApiError> {
        let invalid =
            |at: &str, why: String| ApiError::new(ApiErrorKind::InvalidParams, why).at(at);
        if p.at.len() > MAX_CURVE_SAMPLES {
            let why = format!("{} places; at most {MAX_CURVE_SAMPLES}", p.at.len());
            return Err(invalid("/at", why));
        }
        if let Some(i) = p.at.iter().position(|x| !x.is_finite()) {
            return Err(invalid(&format!("/at/{i}"), "not a finite number".into()));
        }
        let curve = match (p.curve, p.node) {
            (Some(curve), None) => curve,
            (None, Some(node)) => {
                curve_of(&node.op, &node.inputs).map_err(|why| invalid("/node", why))?
            }
            _ => return Err(invalid("/curve", "give a `curve` or a `node`".into())),
        };
        Ok(AiCurveSampleResult {
            values: p.at.iter().map(|x| curve.eval(*x)).collect(),
            curve,
        })
    }
}
