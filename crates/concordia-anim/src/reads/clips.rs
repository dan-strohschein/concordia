//! `anim.clips` (M20 20.2): the project's clips for the Asset Browser, with how well each binds
//! to a model's skeleton.

use std::collections::BTreeSet;

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_assets::{AssetDb, AssetKind, AssetRef, ClipData, project_paths};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::clip_get::ClipKind;
use super::skeleton::model_skin;
use crate::clip::BoundClip;
use crate::key_methods::{CLIP_EXTENSION, invalid, read_clip_file};
use crate::posing::DEFAULT_IMPORTED_RATE;
use crate::preview::skin_skeleton;
use crate::skeleton::Skeleton;

/// List the project's animation clips (imported model clips and .clip.ron files) for the animation editor's Asset Browser. With "mesh" (a model, asset:<id>), each clip also says how many of its bones that model's skeleton has and which it lacks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimClips;

/// `anim.clips` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClipsParams {
    /// A model to match bones against (asset:<id>).
    #[serde(default)]
    pub mesh: Option<String>,
}

/// One clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClipRow {
    /// Its name.
    pub name: String,
    /// What opens it: the .clip.ron path, or asset:<id>#clip/<name>.
    pub clip: String,
    /// Text or imported.
    pub kind: ClipKind,
    /// The file it comes from.
    pub file: String,
    /// Length in frames.
    pub frames: f32,
    /// Frames per second.
    pub rate: f32,
    /// Bones it animates that the model has (with `mesh`).
    pub matched: Option<u32>,
    /// Bones it animates that the model lacks (with `mesh`).
    pub unmatched: Option<Vec<String>>,
    /// Why it couldn't be read, if it couldn't.
    pub problem: Option<String>,
}

/// `anim.clips` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClipsResult {
    /// Every clip, by name then file.
    pub clips: Vec<ClipRow>,
}

impl Method for AnimClips {
    const NAME: &'static str = "anim.clips";
    const MUTATES: bool = false;
    type Params = ClipsParams;
    type Result = ClipsResult;

    fn call(engine: &mut Engine, _: &CallCtx, p: ClipsParams) -> Result<ClipsResult, ApiError> {
        let skeleton = match &p.mesh {
            None => None,
            Some(mesh) => {
                let model: AssetRef = mesh
                    .parse()
                    .map_err(|e| invalid(format!("{mesh}: {e}")).at("/mesh"))?;
                let skin = model_skin(engine, &model).map_err(|e| e.at("/mesh"))?;
                Some(skin_skeleton(engine, &skin).map_err(|e| e.at("/mesh"))?)
            }
        };
        let mut clips = imported_rows(engine, skeleton.as_ref())?;
        let root = engine.project().to_path_buf();
        for path in project_paths(&root)
            .into_iter()
            .filter(|p| p.ends_with(CLIP_EXTENSION))
        {
            clips.push(text_row(engine, &path, skeleton.as_ref()));
        }
        clips.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.file.cmp(&b.file)));
        Ok(ClipsResult { clips })
    }
}

/// Every clip imported from a model (not from a .clip.ron).
fn imported_rows(
    engine: &mut Engine,
    skeleton: Option<&Skeleton>,
) -> Result<Vec<ClipRow>, ApiError> {
    let db = engine
        .state_mut::<AssetDb>()
        .ok_or_else(|| invalid("listing clips needs [assets]"))?;
    let mut rows = Vec::new();
    for info in db.list() {
        if info.path.ends_with(CLIP_EXTENSION) {
            continue;
        }
        for sub in info.sub_assets.iter().filter(|s| s.starts_with("clip/")) {
            let asset = AssetRef::Asset {
                id: info.id,
                sub: Some(sub.clone()),
            };
            let name = sub.trim_start_matches("clip/");
            let mut row = blank(name, asset.to_string(), ClipKind::imported, &info.path);
            match db.load::<ClipData>(&asset, AssetKind::Clip) {
                Ok(data) => {
                    row.rate = data
                        .frame_rate
                        .filter(|r| r.is_finite() && *r > 0.0)
                        .unwrap_or(DEFAULT_IMPORTED_RATE);
                    row.frames = data.duration * row.rate;
                    if let Some(skeleton) = skeleton {
                        match_bones(&mut row, &data, skeleton);
                    }
                }
                Err(e) => row.problem = Some(e.to_string()),
            }
            rows.push(row);
        }
    }
    Ok(rows)
}

/// A .clip.ron's row, read from its text (imported or not yet); bone clips match by their
/// tracks, control clips by their baked import when there is one.
fn text_row(engine: &mut Engine, path: &str, skeleton: Option<&Skeleton>) -> ClipRow {
    let name = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .trim_end_matches(CLIP_EXTENSION);
    let mut row = blank(name, path.to_owned(), ClipKind::text, path);
    let clip = match read_clip_file(engine, path) {
        Ok(Some(clip)) => clip,
        Ok(None) => return row,
        Err(e) => {
            row.problem = Some(e.message);
            return row;
        }
    };
    row.rate = clip.rate as f32;
    row.frames = clip.frames as f32;
    let Some(skeleton) = skeleton else {
        return row;
    };
    if clip.curves.is_empty() {
        match clip.bone_clip(name, stand_in()) {
            Ok(data) => match_bones(&mut row, &data, skeleton),
            Err(problems) => row.problem = Some(crate::clip_text::describe(&problems)),
        }
    } else if let Some(data) = baked(engine, path, name) {
        match_bones(&mut row, &data, skeleton);
    }
    row
}

/// A control clip's import (baked through its rig), if the asset database has one.
fn baked(engine: &mut Engine, path: &str, name: &str) -> Option<ClipData> {
    let db = engine.state_mut::<AssetDb>()?;
    let id = db.list().into_iter().find(|a| a.path == path)?.id;
    let asset = AssetRef::Asset {
        id,
        sub: Some(format!("clip/{name}")),
    };
    db.load(&asset, AssetKind::Clip).ok()
}

/// An entity id standing in for a text clip's prefab entity.
fn stand_in() -> concordia_core::id::EntityId {
    use concordia_core::id::{DeterministicIdGen, IdSource};
    DeterministicIdGen::new(1)
        .next_id()
        .unwrap_or_else(|_| unreachable!("a fresh generator has ids"))
}

fn blank(name: &str, clip: String, kind: ClipKind, file: &str) -> ClipRow {
    ClipRow {
        name: name.to_owned(),
        clip,
        kind,
        file: file.to_owned(),
        frames: 0.0,
        rate: DEFAULT_IMPORTED_RATE,
        matched: None,
        unmatched: None,
        problem: None,
    }
}

/// How many of `data`'s bones `skeleton` has, and which it lacks.
fn match_bones(row: &mut ClipRow, data: &ClipData, skeleton: &Skeleton) {
    let bones: BTreeSet<&str> = data
        .channels
        .iter()
        .map(|c| c.target_name.as_str())
        .collect();
    match BoundClip::bind(data, skeleton) {
        Ok(bound) => {
            row.matched = Some((bones.len() - bound.unmatched().len()) as u32);
            row.unmatched = Some(bound.unmatched().to_vec());
        }
        Err(e) => row.problem = Some(e.to_string()),
    }
}
