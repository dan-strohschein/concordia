//! `rig.read` (12.13b): a rig file's model for the editor's Inspector.

use concordia_api::{ApiError, Audience, CallCtx, Engine, Method};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::{check_text, invalid, rig_state};
use crate::engine::control_keys;
use crate::engine::module::RIG_EXTENSION;
use crate::format::Rig;
use crate::program::binding::zero;
use crate::validate::RigDiagnostic;

/// Read a `.rig.ron` rig as its model, with its problems, for the editor's Inspector (which edits
/// it through rig.apply).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigRead;

/// `rig.read` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RigReadParams {
    /// Project-relative `.rig.ron` path, e.g. "assets/anim/rigs/hero.rig.ron".
    pub path: String,
}

/// `rig.read` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigReadResult {
    /// The rig (null when the file doesn't parse).
    pub rig: Option<Rig>,
    /// Its problems, as `rig.validate` reports them.
    pub diagnostics: Vec<RigDiagnostic>,
    /// The clip channels its animatable controls key, in control order (Add Curve's list).
    pub channels: Vec<RigChannel>,
}

/// One clip channel an animatable control keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigChannel {
    /// `<control>.<field>[.<axis>]`, as clips key it.
    pub channel: String,
    /// Its value before anything keys it (from the control's initial value).
    pub value: f32,
}

impl Method for RigRead {
    const NAME: &'static str = "rig.read";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::editor;
    type Params = RigReadParams;
    type Result = RigReadResult;

    fn call(engine: &mut Engine, _: &CallCtx, p: RigReadParams) -> Result<RigReadResult, ApiError> {
        let text = engine
            .read_text(&p.path, RIG_EXTENSION)?
            .ok_or_else(|| invalid(format!("{} doesn't exist", p.path)).at("/path"))?;
        let state = rig_state(engine)?;
        let checked = check_text(engine, state.units(), &text);
        Ok(RigReadResult {
            channels: checked.rig.as_ref().map_or_else(Vec::new, channels),
            rig: checked.rig,
            diagnostics: checked.diagnostics,
        })
    }
}

/// The channels of `rig`'s animatable controls.
fn channels(rig: &Rig) -> Vec<RigChannel> {
    rig.controls
        .iter()
        .filter(|(_, c)| c.animatable)
        .flat_map(|(name, c)| {
            let value = c
                .initial
                .filter(|v| v.kind() == c.value)
                .unwrap_or(zero(c.value));
            control_keys(name, value)
        })
        .map(|(channel, value)| RigChannel { channel, value })
        .collect()
}
