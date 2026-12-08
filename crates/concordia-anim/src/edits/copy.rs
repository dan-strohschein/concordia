//! `anim.clip_copy` (Create Editable Copy): an imported clip sampled at every frame into a new
//! `.clip.ron` of bone tracks, with its notifies and tracks.

use std::num::NonZeroU32;

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_assets::{AssetRef, ClipData};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::imported::imported_layout;
use crate::clip_text::{Clip, Notifies, describe, write_clip};
use crate::key_methods::{CLIP_EXTENSION, invalid};
use crate::posing::DEFAULT_IMPORTED_RATE;
use crate::preview::skin_skeleton;
use crate::reads::{ResolvedClip, model_skin, resolve_clip};
use crate::sampling::sampled_clip;

/// Create Editable Copy: sample an imported clip (asset:<id>#clip/<name>) at every frame into a new .clip.ron of bone tracks at "path", keeping its notifies and notify tracks, with "source" naming the original and "preview_mesh" its model. "rate" defaults to the clip's own (30 when it has none). One undo step; the path must not exist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimClipCopy;

/// `anim.clip_copy` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClipCopyParams {
    /// The imported clip: asset:<id>#clip/<name>.
    pub clip: String,
    /// The new .clip.ron (project-relative; must not exist).
    pub path: String,
    /// Frames per second (default the clip's own, else 30).
    #[serde(default)]
    pub rate: Option<u32>,
    /// Who is editing (default: the session's actor).
    #[serde(default)]
    pub actor: Option<Actor>,
}

/// `anim.clip_copy` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClipCopyResult {
    /// The new clip.
    pub path: String,
    /// Frames per second.
    pub rate: u32,
    /// Length in frames.
    pub frames: u32,
    /// Bones it animates.
    pub bones: u32,
}

impl Method for AnimClipCopy {
    const NAME: &'static str = "anim.clip_copy";
    const MUTATES: bool = true;
    type Params = ClipCopyParams;
    type Result = ClipCopyResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ClipCopyParams,
    ) -> Result<ClipCopyResult, ApiError> {
        if engine.read_text(&p.path, CLIP_EXTENSION)?.is_some() {
            return Err(invalid(format!("{} already exists; pick a new path", p.path)).at("/path"));
        }
        let (asset, data) = match resolve_clip(engine, &p.clip, "/clip")? {
            ResolvedClip::Imported { asset, data } => (asset, data),
            ResolvedClip::Text { path, .. } => {
                return Err(invalid(format!("{path} is already an editable text clip")).at("/clip"));
            }
        };
        let rate = copy_rate(p.rate, &data)?;
        let clip = copied(engine, &asset, &data, rate)?;
        let text = write_clip(&clip).map_err(|e| invalid(describe(&e)).at("/clip"))?;
        engine.write_text(ctx, Self::NAME, &p.path, CLIP_EXTENSION, &text)?;
        Ok(ClipCopyResult {
            path: p.path,
            rate: clip.rate,
            frames: clip.frames,
            bones: clip.bones.len() as u32,
        })
    }
}

/// The copy's rate: the one asked for, else the clip's own rounded, else 30.
fn copy_rate(asked: Option<u32>, data: &ClipData) -> Result<NonZeroU32, ApiError> {
    if let Some(rate) = asked {
        return NonZeroU32::new(rate)
            .filter(|r| r.get() <= 1000)
            .ok_or_else(|| invalid(format!("rate {rate} must be 1..=1000")).at("/rate"));
    }
    let own = data
        .frame_rate
        .filter(|r| r.is_finite() && (1.0..=1000.0).contains(r))
        .unwrap_or(DEFAULT_IMPORTED_RATE);
    Ok(NonZeroU32::new(own.round() as u32).unwrap_or(NonZeroU32::MIN))
}

/// `data` sampled on its model's skeleton, its notifies on whole frames in their tracks.
fn copied(
    engine: &mut Engine,
    asset: &AssetRef,
    data: &ClipData,
    rate: NonZeroU32,
) -> Result<Clip, ApiError> {
    let model = match asset {
        AssetRef::Asset { id, .. } => AssetRef::Asset { id: *id, sub: None },
        other => other.clone(),
    };
    let skin = model_skin(engine, &model).map_err(|e| e.at("/clip"))?;
    let skeleton = skin_skeleton(engine, &skin)?;
    let mut clip =
        sampled_clip(&skeleton, data, rate).map_err(|e| invalid(e.to_string()).at("/clip"))?;
    let layout = imported_layout(engine, asset)?;
    let mut notifies = Notifies::of_imported(&data.events, &layout, rate.get() as f32);
    let last = clip.frames as f32;
    for f in &mut notifies.firings {
        f.frame = f.frame.round().clamp(0.0, last);
    }
    notifies.firings.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    let mut seen = std::collections::BTreeSet::new();
    notifies
        .firings
        .retain(|f| seen.insert((f.name.clone(), f.frame as u32)));
    notifies
        .into_text(&mut clip)
        .map_err(|e| invalid(e.message).at("/clip"))?;
    clip.source = Some(asset.clone());
    clip.preview_mesh = Some(model);
    Ok(clip)
}
