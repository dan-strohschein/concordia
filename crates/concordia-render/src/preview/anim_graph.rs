//! `animgraph.preview` (M20 20.11, ADR-0422): the Animation Blueprint editor's live preview. A
//! graph plays on a character outside any world, one player per session and graph; each call sets
//! parameters, fires triggers, advances, and renders. View state only: nothing is saved or
//! journaled.

use std::collections::BTreeMap;

use concordia_anim::{
    AnimEvent, CharacterPose, DEFAULT_IMPORTED_RATE, GraphInputs, GraphReport, GraphSource,
    resolve_graph, step_graph,
};
use concordia_api::{ApiError, CallCtx, EncodedImage, Engine, Method};
use concordia_assets::{AnimGraph, AnimNode, AssetRef};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::anim::{
    AnimOverlays, AnimRenderParams, Character, JointPoint, Posed, RenderedStats, model_of,
    parse_ref, render,
};
use super::stage::{
    PreviewBackground, PreviewLighting, bad, check_frames, check_orbit, check_size,
};

/// Play an animation graph on a character, live: set parameters, fire triggers, advance time, and get a PNG with a report (each state machine's active state and cross-fade progress, every node's weight, the clip events crossed). Pass path (an .animgraph.ron) or graph (an unsaved draft). The player is kept per session and graph between calls; reset starts it over. Read-only: nothing is saved or journaled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimGraphPreview;

/// `animgraph.preview` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AnimGraphPreviewParams {
    /// Project-relative .animgraph.ron file (or pass graph).
    #[serde(default)]
    pub path: Option<String>,
    /// An unsaved graph to play instead (the editor's draft).
    #[serde(default)]
    pub graph: Option<AnimGraph>,
    /// The character: a model asset (asset:<id>); default: the model of the graph's first imported clip.
    #[serde(default)]
    pub mesh: Option<String>,
    /// Float parameters to set (they stay set for later calls).
    #[serde(default)]
    pub floats: BTreeMap<String, f32>,
    /// Int parameters to set.
    #[serde(default)]
    pub ints: BTreeMap<String, i32>,
    /// Bool parameters to set.
    #[serde(default)]
    pub bools: BTreeMap<String, bool>,
    /// Triggers to fire on this call's first step.
    #[serde(default)]
    pub fire: Vec<String>,
    /// Travel requests: state machine node → the state to travel to.
    #[serde(default)]
    pub travel: BTreeMap<String, String>,
    /// Seconds to play (0..=10), in steps of at most 1/60 s; 0 only applies the inputs.
    #[serde(default)]
    #[reflect(range(min = 0.0, max = 10.0))]
    pub advance: f32,
    /// Start over first: parameters back at their defaults and every node at its start.
    #[serde(default)]
    pub reset: bool,
    /// Render the image (false: only step and report).
    #[serde(default = "yes")]
    #[reflect(default = true)]
    pub render: bool,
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

/// `animgraph.preview` result (MCP returns `image` as image content).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimGraphPreviewResult {
    /// The PNG (none when render is false).
    pub image: Option<EncodedImage>,
    /// Width in pixels (0 without an image).
    pub width: u32,
    /// Height in pixels (0 without an image).
    pub height: u32,
    /// Where each joint in front of the camera is in the image.
    pub joints: Vec<JointPoint>,
    /// The character's size.
    pub stats: RenderedStats,
    /// The model drawn.
    pub mesh: String,
    /// Seconds played since the player started or was reset.
    pub time: f32,
    /// Evaluation steps this call took.
    pub steps: u32,
    /// Every node's playback (state machines: the active state, the one fading out, the transition
    /// and its progress) and every parameter's value.
    pub report: GraphReport,
    /// Each node's share of the output pose (0..1), by node name.
    pub weights: BTreeMap<String, f32>,
    /// The clip events crossed this call, in firing order.
    pub events: Vec<AnimEvent>,
}

impl Method for AnimGraphPreview {
    const NAME: &'static str = "animgraph.preview";
    const MUTATES: bool = false;
    type Params = AnimGraphPreviewParams;
    type Result = AnimGraphPreviewResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: AnimGraphPreviewParams,
    ) -> Result<AnimGraphPreviewResult, ApiError> {
        check_size(p.width, p.height)?;
        check_orbit(p.yaw, p.pitch, p.distance.unwrap_or(1.0), 0.2..=100.0)?;
        check_frames(p.frames)?;
        let source = source(&p)?;
        let graph = resolve_graph(engine, &source)?;
        let (mesh, character) = character(engine, &p, &graph)?;
        let skins: Vec<AssetRef> = character.skins.iter().map(|(_, s)| s.clone()).collect();
        let inputs = GraphInputs {
            floats: &p.floats,
            ints: &p.ints,
            bools: &p.bools,
            fire: &p.fire,
            travel: &p.travel,
            advance: p.advance,
            reset: p.reset,
        };
        let stepped = step_graph(engine, ctx.session, &source, &graph, &skins, &inputs)?;
        let mut result = AnimGraphPreviewResult {
            image: None,
            width: 0,
            height: 0,
            joints: Vec::new(),
            stats: RenderedStats::default(),
            mesh: mesh.to_string(),
            time: stepped.time,
            steps: stepped.steps,
            report: stepped.report,
            weights: stepped.weights,
            events: stepped.events,
        };
        if p.render {
            let first = stepped
                .poses
                .values()
                .next()
                .cloned()
                .ok_or_else(|| bad("/mesh", format!("{mesh} has no skin to pose")))?;
            let posed = Posed {
                poses: stepped.poses,
                first: CharacterPose {
                    pose: first,
                    frame: 0.0,
                    frames: 0.0,
                    rate: DEFAULT_IMPORTED_RATE,
                },
            };
            let shown = render(engine, &render_params(&p), &character, &posed)?;
            result.image = Some(shown.image);
            result.width = shown.width;
            result.height = shown.height;
            result.joints = shown.joints;
            result.stats = shown.stats;
        }
        Ok(result)
    }
}

/// The graph asked for: exactly one of `path` and `graph`.
fn source(p: &AnimGraphPreviewParams) -> Result<GraphSource, ApiError> {
    match (&p.path, &p.graph) {
        (Some(path), None) => Ok(GraphSource::Path(path.clone())),
        (None, Some(graph)) => Ok(GraphSource::Inline(Box::new(graph.clone()))),
        (Some(_), Some(_)) => Err(bad("", "pass path or graph, not both".to_owned())),
        (None, None) => Err(bad("", "pass path (an .animgraph.ron) or graph".to_owned())),
    }
}

/// The character to show: `mesh`, else the first model (in node name order) one of the graph's
/// clips belongs to.
fn character(
    engine: &mut Engine,
    p: &AnimGraphPreviewParams,
    graph: &AnimGraph,
) -> Result<(AssetRef, Character), ApiError> {
    if let Some(mesh) = parse_ref(p.mesh.as_deref(), "/mesh")? {
        let mesh = model_of(&mesh);
        let character = Character::load(engine, &mesh)?;
        return Ok((mesh, character));
    }
    let mut tried: Vec<AssetRef> = Vec::new();
    for clip in graph.nodes.values().filter_map(|node| match node {
        AnimNode::Clip { clip, .. } => Some(clip),
        _ => None,
    }) {
        let model = model_of(clip);
        if tried.contains(&model) {
            continue;
        }
        // A text clip's asset is the clip file, not a model: it doesn't load as one.
        if let Ok(character) = Character::load(engine, &model) {
            return Ok((model, character));
        }
        tried.push(model);
    }
    Err(bad(
        "/mesh",
        "pass mesh (asset:<id>): none of the graph's clips belongs to a skinned model".to_owned(),
    ))
}

/// `anim.render`'s camera, light and size, for drawing the posed character.
fn render_params(p: &AnimGraphPreviewParams) -> AnimRenderParams {
    AnimRenderParams {
        clip: None,
        draft: None,
        mesh: None,
        rig: None,
        frame: 0.0,
        bones: BTreeMap::new(),
        controls: BTreeMap::new(),
        layers: BTreeMap::new(),
        yaw: p.yaw,
        pitch: p.pitch,
        distance: p.distance,
        lighting: p.lighting,
        background: p.background,
        floor: p.floor,
        overlays: p.overlays.clone(),
        width: p.width,
        height: p.height,
        frames: p.frames,
    }
}
