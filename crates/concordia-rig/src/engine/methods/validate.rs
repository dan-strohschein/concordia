//! `rig.validate` (12.9): a rig file checked without a GPU.

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_assets::AssetRef;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::{ControlSummary, UnitSummary, check_text, invalid, rig_path, rig_state, summaries};
use crate::engine::module::RIG_EXTENSION;
use crate::validate::RigDiagnostic;

/// Check a `.rig.ron` rig without a GPU: its schema, names, references, input types, events,
/// cycles and ranges, and its bones against its skeleton when that skin is imported; warnings
/// (e.g. a forward control no backward unit writes) don't make it invalid. Reads the
/// file as it is now; an invalid rig is a result (`ok: false`), not an error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigValidate;

/// `rig.validate` params: the rig's file or its asset, one of the two.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RigValidateParams {
    /// Project-relative `.rig.ron` path, e.g. "assets/anim/rigs/hero.rig.ron".
    #[serde(default)]
    pub path: Option<String>,
    /// An imported rig ("asset:<id>"); its source file is checked.
    #[serde(default)]
    pub rig: Option<AssetRef>,
}

/// `rig.validate` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigValidateResult {
    /// True when there are no diagnostics.
    pub ok: bool,
    /// Every problem, sorted by path: a JSON Pointer into the rig, what is wrong and a fix.
    pub diagnostics: Vec<RigDiagnostic>,
    /// What doesn't make the rig invalid but is likely a mistake (e.g. a control the forward
    /// event uses that no backward unit writes), sorted by path.
    pub warnings: Vec<RigDiagnostic>,
    /// The rig's units, in name order (empty when the file doesn't parse).
    pub units: Vec<UnitSummary>,
    /// The rig's controls, in name order (empty when the file doesn't parse).
    pub controls: Vec<ControlSummary>,
    /// What wasn't checked, if anything (e.g. bones, when the skeleton isn't imported).
    pub note: Option<String>,
}

impl Method for RigValidate {
    const NAME: &'static str = "rig.validate";
    const MUTATES: bool = false;
    type Params = RigValidateParams;
    type Result = RigValidateResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: RigValidateParams,
    ) -> Result<RigValidateResult, ApiError> {
        let path = match (p.path, p.rig) {
            (Some(path), None) => path,
            (None, Some(rig)) => rig_path(engine, &rig)?,
            _ => return Err(invalid("pass exactly one of `path` and `rig`")),
        };
        let text = engine.read_text(&path, RIG_EXTENSION)?.ok_or_else(|| {
            invalid(format!("{path} doesn't exist"))
                .at("/path")
                .suggest(["create it with rig.apply".to_owned()])
        })?;
        let state = rig_state(engine)?;
        let checked = check_text(engine, state.units(), &text);
        let (units, controls) = summaries(checked.rig.as_ref());
        Ok(RigValidateResult {
            ok: checked.diagnostics.is_empty(),
            diagnostics: checked.diagnostics,
            warnings: checked.warnings,
            units,
            controls,
            note: checked.note,
        })
    }
}
