//! `anim.clip_apply`: structured edits of a text clip, or of an imported clip's notifies.

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::imported::apply_to_imported;
use crate::clip_text::{Clip, ClipEdit, EditError, Notifies, describe, write_clip};
use crate::key_methods::{CLIP_EXTENSION, check_controls, invalid};
use crate::reads::{ResolvedClip, resolve_clip};

/// Apply structured edits to a clip (the Sequence editor's every change), all or nothing, as one undo step. "clip" is a .clip.ron path or asset:<id>#clip/<name>. Edits: SetHeader, SetKeys / DeleteKeys / MoveKeys / SetKeyShape (on "curves" or "layers"), AddEvent / MoveEvent / RemoveEvent / RenameEvent (a firing is its event name and index in frame order), AddTrack / RemoveTrack / RenameTrack (notify tracks), RemoveLayers. Imported clips take only notify edits, written to the model's .import.ron; anim.clip_copy makes an editable copy for the rest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimClipApply;

/// `anim.clip_apply` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClipApplyParams {
    /// The clip: a .clip.ron path or asset:<id>#clip/<name>.
    pub clip: String,
    /// The edits, applied in order.
    pub edits: Vec<ClipEdit>,
    /// Who is editing (default: the session's actor).
    #[serde(default)]
    pub actor: Option<Actor>,
}

/// `anim.clip_apply` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClipApplyResult {
    /// The file written: the .clip.ron, or the model's .import.ron.
    pub path: String,
    /// Whether its text changed (false: the edits changed nothing).
    pub written: bool,
}

impl Method for AnimClipApply {
    const NAME: &'static str = "anim.clip_apply";
    const MUTATES: bool = true;
    type Params = ClipApplyParams;
    type Result = ClipApplyResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ClipApplyParams,
    ) -> Result<ClipApplyResult, ApiError> {
        if p.edits.is_empty() {
            return Err(invalid("give at least one edit").at("/edits"));
        }
        match resolve_clip(engine, &p.clip, "/clip")? {
            ResolvedClip::Text { path, clip } => apply_to_text(engine, ctx, path, *clip, &p.edits),
            ResolvedClip::Imported { asset, data } => {
                apply_to_imported(engine, ctx, Self::NAME, &asset, &data, &p.edits)
            }
        }
    }
}

fn apply_to_text(
    engine: &mut Engine,
    ctx: &CallCtx,
    path: String,
    mut clip: Clip,
    edits: &[ClipEdit],
) -> Result<ClipApplyResult, ApiError> {
    for (i, edit) in edits.iter().enumerate() {
        apply_one(&mut clip, edit).map_err(|e| refused(i, e))?;
        let problems = clip.validate();
        if !problems.is_empty() {
            return Err(invalid(describe(&problems)).at(format!("/edits/{i}")));
        }
    }
    check_controls(engine, &clip)?;
    let text = write_clip(&clip).map_err(|p| invalid(describe(&p)).at("/edits"))?;
    let written = engine.write_text(ctx, AnimClipApply::NAME, &path, CLIP_EXTENSION, &text)?;
    Ok(ClipApplyResult { path, written })
}

/// One edit on a text clip: motion edits directly, notify edits through [`Notifies`].
fn apply_one(clip: &mut Clip, edit: &ClipEdit) -> Result<(), EditError> {
    if edit.apply_motion(clip)? {
        return Ok(());
    }
    let mut notifies = Notifies::of_text(clip);
    notifies.apply(edit, clip.frames as f32)?;
    notifies.into_text(clip)
}

/// An edit's error at `/edits/<i><pointer>`.
pub(super) fn refused(i: usize, e: EditError) -> ApiError {
    invalid(e.message).at(format!("/edits/{i}{}", e.pointer))
}
