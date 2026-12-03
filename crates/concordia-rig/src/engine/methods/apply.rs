//! `rig.apply` (12.9): structured edits of one rig file as one undoable document edit.

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_assets::AssetRef;
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::{check_text, invalid, rig_state};
use crate::engine::module::RIG_EXTENSION;
use crate::format::{FORMAT_VERSION, Rig, read_rig_shape, write_rig};
use crate::patch::{RigEdit, apply_edits};
use crate::validate::RigDiagnostic;

/// Edit a `.rig.ron` rig with structured edits (add, remove or replace a unit; set one unit
/// input; add, remove or replace a control; set an event's order; set or remove a parameter),
/// as one undoable transaction by your actor. A missing file starts a new rig for `skeleton`.
/// The rig is written even when it doesn't validate yet (build rigs in steps) and its
/// diagnostics come back; edits that can't apply (a missing or taken name) change nothing.
/// A running play world picks up a rig that binds; a broken one keeps its last good version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigApply;

/// `rig.apply` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RigApplyParams {
    /// Project-relative `.rig.ron` file, e.g. "assets/anim/rigs/hero.rig.ron".
    pub path: String,
    /// The edits, applied in order, all or nothing.
    pub edits: Vec<RigEdit>,
    /// The skin the rig binds to ("asset:<id>#skin/<n>"): required for a new file; on an
    /// existing one it replaces the rig's skeleton.
    #[serde(default)]
    pub skeleton: Option<AssetRef>,
    /// Who is editing (default: the session's actor).
    #[serde(default)]
    pub actor: Option<Actor>,
}

/// `rig.apply` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigApplyResult {
    /// The rig as it now stands validates clean.
    pub ok: bool,
    /// The edits applied (false: the file is untouched and `diagnostics` says why).
    pub applied: bool,
    /// The file's text changed (one undo step).
    pub written: bool,
    /// What to fix next: the rig's problems, or why the edits were refused.
    pub diagnostics: Vec<RigDiagnostic>,
    /// What wasn't checked, if anything (e.g. bones, when the skeleton isn't imported).
    pub note: Option<String>,
}

impl RigApplyResult {
    /// Edits refused for `diagnostics`; nothing written.
    fn refused(diagnostics: Vec<RigDiagnostic>) -> Self {
        Self {
            ok: false,
            applied: false,
            written: false,
            diagnostics,
            note: None,
        }
    }
}

impl Method for RigApply {
    const NAME: &'static str = "rig.apply";
    const MUTATES: bool = true;
    type Params = RigApplyParams;
    type Result = RigApplyResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: RigApplyParams,
    ) -> Result<RigApplyResult, ApiError> {
        let state = rig_state(engine)?;
        let mut rig = match starting_rig(engine, &p)? {
            Ok(rig) => rig,
            Err(problems) => return Ok(RigApplyResult::refused(problems)),
        };
        if let Some(skeleton) = &p.skeleton {
            rig.skeleton = skeleton.clone();
        }
        if let Err(refused) = apply_edits(&mut rig, &p.edits, state.units()) {
            return Ok(RigApplyResult::refused(refused));
        }
        let text = write_rig(&rig).map_err(|e| invalid(e.to_string()))?;
        // A changed file re-imports and reloads through `documents_changed`, as undo and redo do.
        let written = engine.write_text(ctx, "rig.apply", &p.path, RIG_EXTENSION, &text)?;
        let checked = check_text(engine, state.units(), &text);
        Ok(RigApplyResult {
            ok: checked.diagnostics.is_empty(),
            applied: true,
            written,
            diagnostics: checked.diagnostics,
            note: checked.note,
        })
    }
}

/// The rig in `p.path` (its shape problems, if it doesn't read), or a new one for `p.skeleton`.
fn starting_rig(
    engine: &Engine,
    p: &RigApplyParams,
) -> Result<Result<Rig, Vec<RigDiagnostic>>, ApiError> {
    match engine.read_text(&p.path, RIG_EXTENSION)? {
        Some(text) => Ok(read_rig_shape(&text)),
        None => {
            let skeleton = p.skeleton.clone().ok_or_else(|| {
                invalid(format!(
                    "{} doesn't exist; a new rig needs `skeleton`",
                    p.path
                ))
                .at("/skeleton")
                .suggest(["pass the skin it binds to, e.g. \"asset:<id>#skin/0\"".to_owned()])
            })?;
            Ok(Ok(empty_rig(skeleton)))
        }
    }
}

/// A rig for `skeleton` with nothing in it.
fn empty_rig(skeleton: AssetRef) -> Rig {
    Rig {
        version: FORMAT_VERSION,
        skeleton,
        params: Default::default(),
        controls: Default::default(),
        units: Default::default(),
        setup: Vec::new(),
        forward: Vec::new(),
        backward: Vec::new(),
        symmetry: None,
    }
}
