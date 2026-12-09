//! `anim.render` (M20 20.1, ADR-0420): a character at one frame of a clip, rendered in the
//! preview slot for the animation editor. Read-only: the open scene and the clip are untouched.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_anim::{
    BoneOverride, CharacterPose, ClipInput, PoseInputs, PoseSource, Previews, SourcedPose,
    pose_character,
};
use concordia_api::{ApiError, ApiErrorKind, CallCtx, EncodedImage, Engine, Method};
use concordia_assets::{
    AssetDb, AssetKind, AssetRef, MeshData, MeshRenderer, Skinned, load_prefab,
};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_scene::PrefabDoc;
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use super::stage::{
    FOV_Y_DEGREES, Orbit, PreviewBackground, PreviewLighting, Shot, Stage, bad, builtin_mesh,
    capture, check_frames, check_orbit, check_size, checker_material, checker_texture,
    environment_map, renderer,
};
use crate::module::encoded;
use crate::overlay::Projector;
use crate::{MemoryAssets, Overlays};

/// Render a character at one frame of a clip, as a PNG (the animation editor's viewport). Pass a .clip.ron path or an imported clip (asset:<id>#clip/<name>); with no clip the mesh shows its rest pose. Unkeyed bones and controls override the clip's. Read-only: nothing is saved or changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimRender;

/// What `anim.render` draws over the character.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AnimOverlays {
    /// The skeleton's bones.
    #[serde(default)]
    pub bones: bool,
    /// A bone drawn highlighted (with `bones`).
    #[serde(default)]
    pub selected: Option<String>,
}

/// `anim.render` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AnimRenderParams {
    /// The clip: a .clip.ron path or asset:<id>#clip/<name> (none: the rest pose).
    #[serde(default)]
    pub clip: Option<String>,
    /// An unsaved text clip to show instead of the saved file (as the .clip.ron reads).
    #[serde(default)]
    pub draft: Option<concordia_anim::Clip>,
    /// The character: a model asset (asset:<id>); default: the clip's model or its rig's.
    #[serde(default)]
    pub mesh: Option<String>,
    /// The rig control clips are solved through (default: the clip's).
    #[serde(default)]
    pub rig: Option<String>,
    /// The frame (fractional frames interpolate; looping clips wrap). Default 0.
    #[serde(default)]
    pub frame: f32,
    /// Bone transforms shown over the clip's, by bone name (unkeyed edits).
    #[serde(default)]
    pub bones: BTreeMap<String, BoneOverride>,
    /// Rig control channels over the clip's ("<control>.<field>[.<axis>]" → value).
    #[serde(default)]
    pub controls: BTreeMap<String, f32>,
    /// Text clips: bone layer channels ("<bone>.<part>.<axis>" → value) as if keyed at the shown
    /// frame, so a layer edit previews exactly as Key would write it.
    #[serde(default)]
    pub layers: BTreeMap<String, f32>,
    /// Camera turn around the character, in degrees (0 looks at its front).
    #[serde(default = "default_yaw")]
    #[reflect(default = 30.0, range(min = -360.0, max = 360.0))]
    pub yaw: f32,
    /// Camera height angle, in degrees (-89..=89).
    #[serde(default = "default_pitch")]
    #[reflect(default = 10.0, range(min = -89.0, max = 89.0))]
    pub pitch: f32,
    /// Camera distance in metres (0.2..=100); default: the whole character in view.
    #[serde(default)]
    #[reflect(range(min = 0.2, max = 100.0))]
    pub distance: Option<f32>,
    /// The lighting (default studio).
    #[serde(default)]
    pub lighting: PreviewLighting,
    /// The background (default sky).
    #[serde(default)]
    pub background: PreviewBackground,
    /// A floor under the character's feet (default on).
    #[serde(default = "yes")]
    #[reflect(default = true)]
    pub floor: bool,
    /// What is drawn over the character.
    #[serde(default)]
    pub overlays: AnimOverlays,
    /// Width in pixels (1..=1024).
    #[serde(default = "default_size")]
    #[reflect(default = 512, range(min = 1.0, max = 1024.0))]
    pub width: u32,
    /// Height in pixels (1..=1024).
    #[serde(default = "default_size")]
    #[reflect(default = 512, range(min = 1.0, max = 1024.0))]
    pub height: u32,
    /// Frames to settle the temporal resolve (default: a whole cycle; 1 is fastest, for playback).
    #[serde(default)]
    #[reflect(range(min = 1.0, max = 64.0))]
    pub frames: Option<u32>,
}

fn default_yaw() -> f32 {
    30.0
}

fn default_pitch() -> f32 {
    10.0
}

fn default_size() -> u32 {
    512
}

fn yes() -> bool {
    true
}

/// A joint's position in the image (pixels from the top left), for clicking bones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct JointPoint {
    /// The bone.
    pub name: String,
    /// Pixels from the left.
    pub x: f32,
    /// Pixels from the top.
    pub y: f32,
}

/// The character's size.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct RenderedStats {
    /// Bones in its skeleton.
    pub bones: u32,
    /// Triangles in its meshes.
    pub triangles: u64,
    /// Vertices in its meshes.
    pub vertices: u64,
}

/// `anim.render` result (MCP returns `image` as image content).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimRenderResult {
    /// The PNG.
    pub image: EncodedImage,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The frame shown (wrapped or held into the clip).
    pub frame: f32,
    /// The clip's length in frames (0 without a clip).
    pub frames: f32,
    /// The clip's frames per second.
    pub rate: f32,
    /// The character's size.
    pub stats: RenderedStats,
    /// Where each joint in front of the camera is in the image.
    pub joints: Vec<JointPoint>,
    /// The model drawn (`mesh`, or the one the clip led to).
    pub mesh: String,
}

impl Method for AnimRender {
    const NAME: &'static str = "anim.render";
    const MUTATES: bool = false;
    type Params = AnimRenderParams;
    type Result = AnimRenderResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: AnimRenderParams,
    ) -> Result<AnimRenderResult, ApiError> {
        check_size(p.width, p.height)?;
        check_orbit(p.yaw, p.pitch, p.distance.unwrap_or(1.0), 0.2..=100.0)?;
        check_frames(p.frames)?;
        let clip = with_layers(engine, clip_input(&p)?, &p)?;
        let rig = parse_ref(p.rig.as_deref(), "/rig")?;
        let mesh = character_asset(engine, &p, clip.as_ref(), rig.as_ref())?;
        let character = Character::load(engine, &mesh)?;
        let inputs = PoseInputs {
            rig: rig.as_ref(),
            frame: p.frame,
            controls: &p.controls,
            bones: &p.bones,
        };
        let posed = character.pose(engine, clip.as_ref(), &inputs)?;
        let mut result = render(engine, &p, &character, &posed)?;
        result.mesh = mesh.to_string();
        Ok(result)
    }
}

/// The clip asked for: a draft, a text clip path or an imported clip.
fn clip_input(p: &AnimRenderParams) -> Result<Option<ClipInput>, ApiError> {
    if let Some(draft) = &p.draft {
        return Ok(Some(ClipInput::Draft(Box::new(draft.clone()))));
    }
    Ok(match p.clip.as_deref() {
        None => None,
        Some(s) if s.starts_with("asset:") => parse_ref(Some(s), "/clip")?.map(ClipInput::Imported),
        Some(path) => Some(ClipInput::Path(path.to_owned())),
    })
}

/// `clip` with `p.layers` keyed at the shown frame (a draft); unchanged without layers.
fn with_layers(
    engine: &Engine,
    clip: Option<ClipInput>,
    p: &AnimRenderParams,
) -> Result<Option<ClipInput>, ApiError> {
    if p.layers.is_empty() {
        return Ok(clip);
    }
    let mut draft = match clip {
        Some(ClipInput::Draft(draft)) => *draft,
        Some(ClipInput::Path(path)) => concordia_anim::read_clip_file(engine, &path)?
            .ok_or_else(|| bad("/clip", format!("no clip at {path}")))?,
        _ => {
            return Err(bad(
                "/layers",
                "layers preview on text clips only".to_owned(),
            ));
        }
    };
    let frame = p.frame.round().clamp(0.0, draft.frames as f32) as u32;
    for (channel, value) in &p.layers {
        let keys = draft.layers.entry(channel.clone()).or_default();
        let key = keys
            .iter()
            .find(|k| k.frame == frame)
            .copied()
            .unwrap_or(concordia_anim::Key {
                frame,
                value: 0.0,
                interp: Default::default(),
                tangent: Default::default(),
            });
        concordia_anim::put_key(
            keys,
            concordia_anim::Key {
                value: *value,
                ..key
            },
        );
    }
    let problems = draft.validate();
    if let Some(first) = problems.first() {
        return Err(
            bad("/layers", concordia_anim::describe_clip(&problems)).suggest([first.path.clone()])
        );
    }
    Ok(Some(ClipInput::Draft(Box::new(draft))))
}

pub(super) fn parse_ref(text: Option<&str>, at: &str) -> Result<Option<AssetRef>, ApiError> {
    text.map(|t| {
        t.parse::<AssetRef>()
            .map_err(|e| bad(at, format!("{t}: {e}")))
    })
    .transpose()
}

/// The model to show: `mesh`, else the imported clip's model, else the text clip's preview mesh,
/// else its rig's model.
fn character_asset(
    engine: &mut Engine,
    p: &AnimRenderParams,
    clip: Option<&ClipInput>,
    rig: Option<&AssetRef>,
) -> Result<AssetRef, ApiError> {
    if let Some(mesh) = parse_ref(p.mesh.as_deref(), "/mesh")? {
        return Ok(model_of(&mesh));
    }
    if let Some(ClipInput::Imported(clip)) = clip {
        return Ok(model_of(clip));
    }
    let (preview_mesh, text_rig) = match clip {
        Some(ClipInput::Path(path)) => {
            let text = concordia_anim::read_clip_file(engine, path)
                .map_err(|e| e.at("/clip"))?
                .ok_or_else(|| bad("/clip", format!("no clip at {path}")))?;
            (text.preview_mesh, text.rig)
        }
        Some(ClipInput::Draft(draft)) => (draft.preview_mesh.clone(), draft.rig.clone()),
        _ => (None, None),
    };
    if let Some(mesh) = preview_mesh {
        return Ok(model_of(&mesh));
    }
    let rig = rig.cloned().or(text_rig).ok_or_else(|| {
        bad(
            "/mesh",
            "pass mesh (asset:<id>): this clip names no model or rig".to_owned(),
        )
    })?;
    let skin = engine
        .state::<Arc<Previews>>()
        .and_then(|p| p.rig().cloned())
        .and_then(|r| r.rig_skin(engine, &rig))
        .ok_or_else(|| {
            bad(
                "/rig",
                format!("rig {rig} can't be loaded to find its model"),
            )
        })?;
    Ok(model_of(&skin))
}

/// The model asset a sub-asset belongs to (`asset:<id>#clip/x` → `asset:<id>`).
pub(super) fn model_of(reference: &AssetRef) -> AssetRef {
    match reference {
        AssetRef::Asset { id, .. } => AssetRef::Asset { id: *id, sub: None },
        builtin => builtin.clone(),
    }
}

/// A model loaded for previews: its prefab, its skins and its size.
#[derive(Debug)]
pub(super) struct Character {
    prefab: PrefabDoc,
    /// Each skinned entity's skin, in id order.
    pub(super) skins: Vec<(EntityId, AssetRef)>,
    stats: RenderedStats,
}

impl Character {
    pub(super) fn load(engine: &mut Engine, mesh: &AssetRef) -> Result<Self, ApiError> {
        let prefab = load_prefab(engine, mesh).map_err(|e| e.at("/mesh"))?;
        let skins = concordia_assets::prefab_skins(&prefab);
        let meshes: Vec<AssetRef> = prefab
            .entities
            .iter()
            .filter_map(|entity| component::<MeshRenderer>(entity, "MeshRenderer"))
            .map(|renderer| renderer.mesh)
            .collect();
        if skins.is_empty() {
            return Err(bad("/mesh", format!("{mesh} has no skinned mesh to pose")));
        }
        let stats = mesh_stats(engine, &meshes);
        Ok(Self {
            prefab,
            skins,
            stats,
        })
    }

    /// Every distinct skin posed; the first skin's answer says where in the clip it is.
    fn pose(
        &self,
        engine: &mut Engine,
        clip: Option<&ClipInput>,
        inputs: &PoseInputs<'_>,
    ) -> Result<Posed, ApiError> {
        let mut poses: BTreeMap<AssetRef, SourcedPose> = BTreeMap::new();
        let mut first: Option<CharacterPose> = None;
        for (_, skin) in &self.skins {
            if poses.contains_key(skin) {
                continue;
            }
            let posed = pose_character(engine, skin, clip, inputs)?;
            poses.insert(skin.clone(), posed.pose.clone());
            first.get_or_insert(posed);
        }
        let first = first.ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "no skin posed"))?;
        Ok(Posed { poses, first })
    }
}

/// A prefab entity's component, if it has one that reads as `T`.
fn component<T: serde::de::DeserializeOwned>(
    entity: &concordia_scene::EntityDoc,
    name: &str,
) -> Option<T> {
    let json = entity.components.get(name)?.to_json().ok()?;
    serde_json::from_value(json).ok()
}

/// The vertices and triangles of `meshes` (unloadable meshes count as empty).
fn mesh_stats(engine: &mut Engine, meshes: &[AssetRef]) -> RenderedStats {
    let Some(db) = engine.state_mut::<AssetDb>() else {
        return RenderedStats::default();
    };
    let mut stats = RenderedStats::default();
    for mesh in meshes {
        if let Ok(data) = db.load::<MeshData>(mesh, AssetKind::Mesh) {
            stats.vertices += data.positions.len() as u64;
            stats.triangles += (data.indices.len() / 3) as u64;
        }
    }
    stats
}

/// The poses by skin, and the first skin's place in the clip.
pub(super) struct Posed {
    pub(super) poses: BTreeMap<AssetRef, SourcedPose>,
    pub(super) first: CharacterPose,
}

/// Answers each skinned entity of the preview world with its skin's pose.
#[derive(Debug)]
struct SkinPoses(BTreeMap<AssetRef, SourcedPose>);

impl PoseSource for SkinPoses {
    fn pose(&self, world: &World, entity: EntityId) -> Option<SourcedPose> {
        let skin = &world.get::<Skinned>(entity)?.skin;
        self.0.get(skin).cloned()
    }
}

/// Builds the world, frames the camera and renders.
pub(super) fn render(
    engine: &mut Engine,
    p: &AnimRenderParams,
    character: &Character,
    posed: &Posed,
) -> Result<AnimRenderResult, ApiError> {
    let mut assets = MemoryAssets::default();
    let environment = assets.insert_texture(
        &format!("preview-env-{:?}", p.lighting),
        environment_map(p.lighting),
    );
    let checker = assets.insert_material("preview-checker", checker_material());
    assets.insert_texture("preview-checker-texture", checker_texture());
    let mut world = World::new();
    concordia_scene::load_entities(&character.prefab.entities, &mut world, engine.registry())
        .map_err(|e| bad("/mesh", format!("the model's prefab: {e}")))?;
    let joints = joint_positions(&world, character, &posed.poses);
    let (low, high) = bounds(&joints);
    let height = (high.y - low.y).max(0.2);
    let target = (low + high) / 2.0;
    let fit =
        height * 0.6 / (FOV_Y_DEGREES.to_radians() / 2.0).tan() + (high - low).length() * 0.25;
    let view = Orbit {
        yaw: p.yaw,
        pitch: p.pitch,
        distance: p.distance.unwrap_or(fit),
        target,
    }
    .view();
    let mut stage = Stage::lit_on(
        world,
        p.lighting,
        &view,
        environment,
        p.background == PreviewBackground::sky,
    )?;
    if p.floor {
        let floor = stage.place(
            Vec3::new(target.x, low.y.min(0.0), target.z),
            Quat::IDENTITY,
            Vec3::splat((height * 4.0).max(4.0)),
        )?;
        stage.insert(floor, renderer(builtin_mesh("plane"), checker.clone()))?;
    }
    if p.background == PreviewBackground::checker {
        stage.backdrop(view.eye, view.target, checker)?;
    }
    let overlays = p.overlays.bones.then(|| Overlays {
        skeleton: true,
        selected_bone: p.overlays.selected.clone(),
        ..Overlays::default()
    });
    let shot = Shot {
        view: view.clone(),
        width: p.width,
        height: p.height,
        frames: p.frames,
        overlays,
    };
    let poses = SkinPoses(posed.poses.clone());
    let image = capture(engine, &stage.world, Some(&poses), &mut assets, shot)?;
    let projector = Projector::of(&view, p.width as f32, p.height as f32);
    let points = projector.map_or_else(Vec::new, |projector| {
        joints
            .into_iter()
            .filter_map(|(name, at)| {
                let [x, y] = projector.project(at)?;
                Some(JointPoint { name, x, y })
            })
            .collect()
    });
    let bones = posed
        .poses
        .values()
        .map(|p| p.skeleton.joints().len() as u32)
        .max()
        .unwrap_or(0);
    Ok(AnimRenderResult {
        image: encoded(&image)?,
        width: image.width,
        height: image.height,
        frame: posed.first.frame,
        frames: posed.first.frames,
        rate: posed.first.rate,
        stats: RenderedStats {
            bones,
            ..character.stats
        },
        joints: points,
        mesh: String::new(),
    })
}

/// Every posed joint's world position, by name (the first skin to name a bone wins).
fn joint_positions(
    world: &World,
    character: &Character,
    poses: &BTreeMap<AssetRef, SourcedPose>,
) -> Vec<(String, Vec3)> {
    let mut out: Vec<(String, Vec3)> = Vec::new();
    for (entity, skin) in &character.skins {
        let Some(posed) = poses.get(skin) else {
            continue;
        };
        let place =
            concordia_scene::builtin::world_transform(world, *entity).unwrap_or(Mat4::IDENTITY);
        let Ok(space) = posed.skeleton.entity_space(&posed.pose) else {
            continue;
        };
        for (joint, matrix) in posed.skeleton.joints().iter().zip(space) {
            if out.iter().any(|(name, _)| *name == joint.name) {
                continue;
            }
            out.push((
                joint.name.clone(),
                (place * matrix).transform_point3(Vec3::ZERO),
            ));
        }
    }
    out
}

/// The box around `points` (a unit box at the origin when there are none).
fn bounds(points: &[(String, Vec3)]) -> (Vec3, Vec3) {
    if points.is_empty() {
        return (Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 1.0, 0.5));
    }
    points.iter().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(lo, hi), (_, p)| (lo.min(*p), hi.max(*p)),
    )
}
