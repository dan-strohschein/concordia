//! `anim.preview` (M12 12.10b, ADR-0264): an edit-world entity shown at one frame of a clip,
//! through 12.6a's `PoseSource`. A preview is view state, like `viewport.overlays`: never saved,
//! journaled or hashed. Control clips are posed by the rig module through [`ClipRig`], which it
//! injects, so animation never depends on rigging.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, EntityRef, Method, WorldSel};
use concordia_assets::{AssetDb, AssetRef, Skinned};
use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use crate::clip::BoundClip;
use crate::clip_text::{Clip, ClipCurves};
use crate::graph_preview::GraphSessions;
use crate::key_methods::{clip_error, existing, invalid};
use crate::library::load_skeleton;
use crate::source::{PoseSource, SourcedPose};

/// What anim asks of the rig module for control clips (the rig module implements it).
pub trait ClipRig: Send + Sync + fmt::Debug {
    /// The controls of `rig` that clips may key, or `None` when it can't be loaded.
    fn controls(&self, engine: &mut Engine, rig: &AssetRef) -> Option<Vec<String>>;

    /// Edit-world `entity` posed by its rig, with the controls `channels` key
    /// (`"<control>.<field>[.<axis>]"` → value) set from them and the rest as authored; `None`
    /// when it has no rig this can solve.
    fn pose(
        &self,
        world: &World,
        entity: EntityId,
        channels: &BTreeMap<String, f32>,
    ) -> Option<SourcedPose>;

    /// `rig` on `skin`, outside any world, solved from the rest pose with `channels` set on its
    /// controls and the rest at their defaults (`anim.render`); an error names what failed.
    fn pose_rig(
        &self,
        engine: &mut Engine,
        rig: &AssetRef,
        skin: &AssetRef,
        channels: &BTreeMap<String, f32>,
    ) -> Result<SourcedPose, String>;

    /// The skin `rig` is built on (its `skeleton`), or `None` when it can't be loaded.
    fn rig_skin(&self, engine: &mut Engine, rig: &AssetRef) -> Option<AssetRef>;
}

/// What a preview shows: sampled control channels (posed by the rig) or a bone pose.
#[derive(Debug, Clone)]
enum Shown {
    Channels(BTreeMap<String, f32>),
    Bones(SourcedPose),
}

#[derive(Debug, Clone)]
struct Preview {
    path: String,
    /// The frame asked for.
    frame: f32,
    /// The frame shown: `frame` wrapped or held into the clip.
    at: f32,
    shown: Shown,
}

#[derive(Debug, Default)]
struct State {
    previews: BTreeMap<EntityId, Preview>,
    generation: u64,
}

/// The previewed entities (shared by `anim.preview` and the renderer's pose source).
#[derive(Debug, Default)]
pub struct Previews {
    state: Mutex<State>,
    rig: Option<Arc<dyn ClipRig>>,
    graphs: GraphSessions,
}

impl Previews {
    /// No previews; control clips are posed through `rig`, when given.
    pub fn new(rig: Option<Arc<dyn ClipRig>>) -> Self {
        Self {
            state: Mutex::default(),
            rig,
            graphs: GraphSessions::default(),
        }
    }

    /// The graphs `animgraph.preview` is playing.
    pub fn graphs(&self) -> &GraphSessions {
        &self.graphs
    }

    /// The rig module's side, if it was injected.
    pub fn rig(&self) -> Option<&Arc<dyn ClipRig>> {
        self.rig.as_ref()
    }

    /// The entities previewed, with their clip and frame, sorted.
    pub fn list(&self) -> Vec<(EntityId, String, f32)> {
        self.lock()
            .previews
            .iter()
            .map(|(e, p)| (*e, p.path.clone(), p.frame))
            .collect()
    }

    /// The clip `entity` previews and the frame it shows (wrapped or held into the clip).
    pub fn shown(&self, entity: EntityId) -> Option<(String, f32)> {
        let state = self.lock();
        let preview = state.previews.get(&entity)?;
        Some((preview.path.clone(), preview.at))
    }

    /// The control channels `entity`'s preview sets (empty without one, or for a bone clip).
    pub fn channels(&self, entity: EntityId) -> BTreeMap<String, f32> {
        match self.lock().previews.get(&entity).map(|p| &p.shown) {
            Some(Shown::Channels(channels)) => channels.clone(),
            _ => BTreeMap::new(),
        }
    }

    /// Shows `values` (channel → value) over `entity`'s control-clip preview until it is next
    /// sampled, e.g. a control drag in progress; false when it previews no control clip.
    pub fn show_channels(
        &self,
        entity: EntityId,
        values: impl IntoIterator<Item = (String, f32)>,
    ) -> bool {
        let mut state = self.lock();
        let Some(Shown::Channels(channels)) = state.previews.get_mut(&entity).map(|p| &mut p.shown)
        else {
            return false;
        };
        channels.extend(values);
        state.generation = state.generation.wrapping_add(1);
        true
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, entity: EntityId, preview: Option<Preview>) {
        let mut state = self.lock();
        match preview {
            Some(p) => state.previews.insert(entity, p),
            None => state.previews.remove(&entity),
        };
        state.generation = state.generation.wrapping_add(1);
    }

    /// Samples again the previews of clips in `changed` (an edit, undo or redo); one that no
    /// longer evaluates is dropped and logged.
    pub fn refresh(&self, engine: &mut Engine, changed: &[&str]) {
        let stale: Vec<(EntityId, String, f32)> = self
            .list()
            .into_iter()
            .filter(|(_, path, _)| changed.contains(&path.as_str()))
            .collect();
        for (entity, path, frame) in stale {
            match evaluate(engine, entity, &path, frame) {
                Ok((shown, at)) => self.set(
                    entity,
                    Some(Preview {
                        path,
                        frame,
                        at,
                        shown,
                    }),
                ),
                Err(e) => {
                    tracing::warn!(target: "concordia::anim", %entity, path, error = %e.message, "preview dropped");
                    self.set(entity, None);
                }
            }
        }
    }
}

impl PoseSource for Previews {
    fn pose(&self, world: &World, entity: EntityId) -> Option<SourcedPose> {
        let shown = self.lock().previews.get(&entity)?.shown.clone();
        match shown {
            Shown::Bones(pose) => Some(pose),
            Shown::Channels(channels) => self.rig.as_ref()?.pose(world, entity, &channels),
        }
    }

    fn generation(&self) -> u64 {
        self.lock().generation
    }
}

/// Show an edit-world character at one frame of a clip, for edit views and captures (e.g. {"entity": "<id>", "path": "assets/anim/clips/wave.clip.ron", "frame": 12}); "path": null clears it. Control clips pose the character through its RigInstance (keyed controls take the clip's values); bone clips pose it directly. View state only: never saved, journaled or hashed. Editing the clip refreshes the preview.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimPreview;

/// `anim.preview` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PreviewParams {
    /// The skinned edit-world entity.
    pub entity: EntityRef,
    /// The clip (.clip.ron); null clears the entity's preview.
    pub path: Option<String>,
    /// The frame (fractional frames interpolate; looping clips wrap). Default 0.
    pub frame: Option<f32>,
}

/// `anim.preview` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PreviewResult {
    /// The entity.
    pub entity: EntityId,
    /// The clip shown, if any.
    pub path: Option<String>,
    /// The frame shown.
    pub frame: f32,
    /// Whether edit views now pose it (false: cleared, or a control clip on an entity without a rig the rig module can solve).
    pub posed: bool,
}

impl Method for AnimPreview {
    const NAME: &'static str = "anim.preview";
    const MUTATES: bool = false;
    type Params = PreviewParams;
    type Result = PreviewResult;

    fn call(engine: &mut Engine, _: &CallCtx, p: PreviewParams) -> Result<PreviewResult, ApiError> {
        let previews = engine.state::<Arc<Previews>>().cloned().ok_or_else(|| {
            ApiError::new(ApiErrorKind::Internal, "the [anim] module isn't running")
        })?;
        let entity = p.entity.resolve(engine.world(WorldSel::edit)?)?;
        let frame = p.frame.unwrap_or(0.0);
        if !frame.is_finite() {
            return Err(invalid(format!("frame {frame} is not finite")).at("/frame"));
        }
        let Some(path) = p.path else {
            previews.set(entity, None);
            return Ok(PreviewResult {
                entity,
                path: None,
                frame,
                posed: false,
            });
        };
        let (shown, at) = evaluate(engine, entity, &path, frame)?;
        previews.set(
            entity,
            Some(Preview {
                path: path.clone(),
                frame,
                at,
                shown,
            }),
        );
        let posed = previews
            .pose(engine.world(WorldSel::edit)?, entity)
            .is_some();
        Ok(PreviewResult {
            entity,
            path: Some(path),
            frame,
            posed,
        })
    }
}

/// What `entity` shows at `frame` of the clip at `path`, and the frame shown (wrapped or held).
fn evaluate(
    engine: &mut Engine,
    entity: EntityId,
    path: &str,
    frame: f32,
) -> Result<(Shown, f32), ApiError> {
    let clip = existing(engine, path)?;
    let curves = ClipCurves::new(&clip).map_err(|e| clip_error(path, &e, "/path"))?;
    let at = curves.wrap_frame(frame);
    if !clip.curves.is_empty() {
        let channels = curves
            .channels()
            .filter_map(|c| Some((c.to_owned(), curves.sample_frame(c, at)?)))
            .collect();
        return Ok((Shown::Channels(channels), at));
    }
    bone_pose(engine, entity, &clip, at / clip.rate as f32).map(|pose| (Shown::Bones(pose), at))
}

/// `entity`'s skeleton posed by `clip`'s bone tracks at `seconds`.
fn bone_pose(
    engine: &mut Engine,
    entity: EntityId,
    clip: &Clip,
    seconds: f32,
) -> Result<SourcedPose, ApiError> {
    let skin = engine
        .world(WorldSel::edit)?
        .get::<Skinned>(entity)
        .map(|s| s.skin.clone())
        .ok_or_else(|| {
            invalid(format!("entity {entity} has no Skinned component to pose")).at("/entity")
        })?;
    posed_by_bones(engine, &skin, clip, seconds, entity)
}

/// The skeleton of `skin` posed by `clip`'s bone tracks at `seconds`.
pub fn clip_pose(
    engine: &mut Engine,
    skin: &AssetRef,
    clip: &Clip,
    seconds: f32,
) -> Result<SourcedPose, ApiError> {
    use concordia_core::id::{DeterministicIdGen, IdSource};
    let stand_in = DeterministicIdGen::new(1)
        .next_id()
        .map_err(|e| internal(e.to_string()))?;
    posed_by_bones(engine, skin, clip, seconds, stand_in)
}

/// [`clip_pose`] with `target` standing in for the clip's prefab entity.
fn posed_by_bones(
    engine: &mut Engine,
    skin: &AssetRef,
    clip: &Clip,
    seconds: f32,
    target: EntityId,
) -> Result<SourcedPose, ApiError> {
    let skeleton = skin_skeleton(engine, skin)?;
    let data = clip
        .bone_clip("preview", target)
        .map_err(|e| internal(crate::clip_text::describe(&e)))?;
    let bound = BoundClip::bind(&data, &skeleton).map_err(|e| internal(e.to_string()))?;
    let mut pose = skeleton.rest_pose();
    bound
        .sample(seconds, &mut pose)
        .map_err(|e| internal(e.to_string()))?;
    Ok(SourcedPose {
        skeleton: Arc::new(skeleton),
        pose,
    })
}

/// The skeleton of `skin`, loaded through the asset database.
pub(crate) fn skin_skeleton(
    engine: &mut Engine,
    skin: &AssetRef,
) -> Result<crate::skeleton::Skeleton, ApiError> {
    let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
    let db = db.ok_or_else(|| internal("posing a skeleton needs [assets]".to_owned()))?;
    load_skeleton(db, registry, skin).map_err(|e| internal(e.to_string()))
}

fn internal(message: String) -> ApiError {
    ApiError::new(ApiErrorKind::Internal, message)
}
