//! The oracle's case files: `<case>.spec.json` (what to build and play) and `<case>.json` (what
//! Godot measured). The format is written down in `tools/godot-oracle/README.md`.

use std::collections::BTreeMap;

use concordia_assets::{AnimGraph, AnimNode, Parameter};
use serde::{Deserialize, Serialize};

/// A case: a graph played on a skeleton, or a Godot `Curve` sampled alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum OracleSpec {
    /// An animation graph case.
    Graph(GraphSpec),
    /// A unit curve case (refinement Q12).
    Curve(CurveSpec),
}

/// A graph case: skeleton, clips, graph, the per-tick script and what to sample.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphSpec {
    /// What the case checks.
    pub description: String,
    /// Ticks per second (dt = 1 / fps).
    pub fps: u32,
    /// Ticks played, numbered from 1.
    pub ticks: u32,
    /// Bones, parents first.
    pub skeleton: Vec<BoneSpec>,
    /// Clips over the bones.
    pub clips: Vec<ClipSpec>,
    /// The `.animgraph.ron` graph as JSON (its serde shape); a clip node's `clip` is a clip name.
    pub graph: serde_json::Value,
    /// Parameter sets, triggers and travel requests, applied before their tick's advance.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub script: Vec<ScriptEntry>,
    /// The bones and ticks recorded.
    pub sample: SampleSpec,
}

/// One bone's rest transform relative to its parent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoneSpec {
    /// Unique name.
    pub name: String,
    /// The parent bone (listed earlier), or none for a root.
    pub parent: Option<String>,
    /// Rest translation.
    pub translation: [f32; 3],
    /// Rest rotation (unit quaternion, xyzw).
    pub rotation: [f32; 4],
    /// Rest scale.
    pub scale: [f32; 3],
}

/// A clip: linear keyed tracks; its length is its last key's time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipSpec {
    /// Unique name.
    pub name: String,
    /// Seconds; some track's last key is here.
    pub length: f32,
    /// Its tracks.
    pub tracks: Vec<TrackSpec>,
}

/// Which part of a bone's local transform a track keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackPath {
    /// Translation (xyz).
    Translation,
    /// Rotation (unit quaternion, xyzw).
    Rotation,
    /// Scale (xyz).
    Scale,
}

impl TrackPath {
    /// Floats per key.
    pub fn width(self) -> usize {
        match self {
            Self::Rotation => 4,
            Self::Translation | Self::Scale => 3,
        }
    }
}

/// One linearly interpolated track of one bone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackSpec {
    /// The bone.
    pub bone: String,
    /// What it keys.
    pub path: TrackPath,
    /// Key times: at least zero, strictly increasing.
    pub times: Vec<f32>,
    /// One value per key.
    pub values: Vec<Vec<f32>>,
}

/// A parameter value in the script (typed by the graph's declaration).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    /// For a bool parameter.
    Bool(bool),
    /// For a float or int parameter.
    Number(f64),
}

/// What happens before one tick's advance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptEntry {
    /// The tick (1-based).
    pub tick: u32,
    /// Parameters set (they persist).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, ParamValue>,
    /// Triggers fired for this tick only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fire: Vec<String>,
    /// Travel requests: state machine node → target state.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub travel: BTreeMap<String, String>,
}

/// The bones recorded, after the listed ticks (every tick when none are listed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleSpec {
    /// Bone names.
    pub bones: Vec<String>,
    /// Ticks (1-based); `None` records every tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks: Option<Vec<u32>>,
    /// Tick alignment windows for Godot's switch timing (ADR-0282 point 3); none compares tick to tick.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub align: Vec<AlignSpec>,
}

impl SampleSpec {
    /// The engine tick compared with Godot's tick `tick` (`tick` itself outside every window).
    pub fn engine_tick(&self, tick: u32) -> u32 {
        self.align
            .iter()
            .find(|a| (a.from..=a.to).contains(&tick))
            .map_or(tick, |a| tick - a.lag)
    }

    /// Whether tick `tick` is recorded.
    pub fn sampled(&self, tick: u32) -> bool {
        self.ticks.as_ref().is_none_or(|t| t.contains(&tick))
    }
}

/// Godot's samples at ticks `from..=to` are compared with the engine's `lag` ticks earlier: Godot
/// starts a switched-in input (and its cross-fade) at 0 on the switch tick, where the engine
/// advances it by dt (ADR-0282 point 3), so after a switch Godot runs `lag` ticks behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlignSpec {
    /// The first Godot tick aligned.
    pub from: u32,
    /// The last Godot tick aligned.
    pub to: u32,
    /// How many ticks Godot runs behind in the window (≥ 1, < `from`).
    pub lag: u32,
}

/// A unit curve case: points with free tangents, sampled at `xs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveSpec {
    /// What the case checks.
    pub description: String,
    /// The points, at increasing x.
    pub points: Vec<CurvePointSpec>,
    /// Where to sample.
    pub xs: Vec<f32>,
}

/// One curve point with its left and right tangents as Godot stores them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurvePointSpec {
    /// Position.
    pub x: f32,
    /// Value.
    pub y: f32,
    /// Left tangent.
    pub left: f32,
    /// Right tangent.
    pub right: f32,
}

/// The clip reference a spec's clip names become, in a file with id `file`.
pub fn clip_ref(file: &str, clip: &str) -> String {
    format!("asset:{file}#clip/{clip}")
}

impl OracleSpec {
    /// Checks the case can be built and played the same way in Godot and in Concordia.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Graph(g) => g.validate(),
            Self::Curve(c) => c.validate(),
        }
    }
}

/// A placeholder file id for checking a graph before it is imported.
const PLACEHOLDER: &str = "018bcfe5-6800-7000-a424-6c55076b137f";

impl GraphSpec {
    /// Every rule [`OracleSpec::validate`] promises for a graph case.
    pub fn validate(&self) -> Result<(), String> {
        if self.fps == 0 || self.ticks == 0 {
            return Err(format!(
                "fps ({}) and ticks ({}) must be > 0",
                self.fps, self.ticks
            ));
        }
        self.check_skeleton()?;
        self.clips.iter().try_for_each(|c| self.check_clip(c))?;
        let graph = self.anim_graph(PLACEHOLDER)?;
        self.check_clip_nodes(&graph)?;
        self.script
            .iter()
            .try_for_each(|e| self.check_entry(e, &graph))?;
        self.check_sample()
    }

    /// The graph with clip names turned into references into file `file`, validated.
    pub fn anim_graph(&self, file: &str) -> Result<AnimGraph, String> {
        let mut value = self.graph.clone();
        let nodes = value
            .get_mut("nodes")
            .and_then(serde_json::Value::as_object_mut)
            .ok_or("the graph has no nodes object")?;
        for (name, node) in nodes.iter_mut() {
            if let Some(clip) = node.get_mut("Clip").and_then(|c| c.get_mut("clip")) {
                let clip_name = clip
                    .as_str()
                    .ok_or(format!("node {name}: clip must be a clip name"))?;
                *clip = serde_json::Value::String(clip_ref(file, clip_name));
            }
        }
        let graph: AnimGraph = serde_json::from_value(value).map_err(|e| format!("graph: {e}"))?;
        graph.validate().map_err(|e| format!("graph: {e}"))?;
        Ok(graph)
    }

    /// The bone named `name`'s index.
    pub fn bone(&self, name: &str) -> Option<usize> {
        self.skeleton.iter().position(|b| b.name == name)
    }

    /// The engine tick compared with Godot's tick `tick` (`tick` itself outside every window).
    pub fn engine_tick(&self, tick: u32) -> u32 {
        self.sample.engine_tick(tick)
    }

    /// Whether tick `tick` is recorded.
    pub fn sampled(&self, tick: u32) -> bool {
        self.sample.sampled(tick)
    }

    fn check_skeleton(&self) -> Result<(), String> {
        if self.skeleton.is_empty() {
            return Err("the skeleton has no bones".into());
        }
        for (i, bone) in self.skeleton.iter().enumerate() {
            if self.bone(&bone.name) != Some(i) {
                return Err(format!("bone {} is listed twice", bone.name));
            }
            if let Some(parent) = &bone.parent
                && !self.skeleton[..i].iter().any(|b| &b.name == parent)
            {
                return Err(format!(
                    "bone {}: parent {parent} isn't a bone listed before it",
                    bone.name
                ));
            }
            let floats = bone
                .translation
                .iter()
                .chain(&bone.rotation)
                .chain(&bone.scale);
            if floats.clone().any(|v| !v.is_finite()) || !unit(&bone.rotation) {
                return Err(format!(
                    "bone {}: rest values must be finite and the rotation a unit quaternion",
                    bone.name
                ));
            }
        }
        Ok(())
    }

    fn check_clip(&self, clip: &ClipSpec) -> Result<(), String> {
        let at = |reason: String| format!("clip {}: {reason}", clip.name);
        if self.clips.iter().filter(|c| c.name == clip.name).count() != 1 {
            return Err(at("is listed twice".into()));
        }
        if !(clip.length.is_finite() && clip.length > 0.0) {
            return Err(at(format!("length {} must be > 0", clip.length)));
        }
        for track in &clip.tracks {
            check_track(track, clip.length, |b| self.bone(b).is_some()).map_err(at)?;
        }
        // The engine's clip length is its last key's time; Godot's is `length`.
        let last = clip.tracks.iter().filter_map(|t| t.times.last()).copied();
        if last.fold(f32::MIN, f32::max) != clip.length {
            return Err(at(format!(
                "no track's last key is at its length {}",
                clip.length
            )));
        }
        Ok(())
    }

    fn check_clip_nodes(&self, graph: &AnimGraph) -> Result<(), String> {
        for (name, node) in &graph.nodes {
            if let AnimNode::Clip { clip, .. } = node {
                let wanted = clip.to_string();
                if !self
                    .clips
                    .iter()
                    .any(|c| clip_ref(PLACEHOLDER, &c.name) == wanted)
                {
                    return Err(format!("node {name} plays a clip the spec lacks: {wanted}"));
                }
            }
        }
        Ok(())
    }

    fn check_entry(&self, entry: &ScriptEntry, graph: &AnimGraph) -> Result<(), String> {
        let at = |reason: String| format!("script tick {}: {reason}", entry.tick);
        if !(1..=self.ticks).contains(&entry.tick) {
            return Err(at(format!("tick must be in 1..={}", self.ticks)));
        }
        for (name, value) in &entry.set {
            check_value(graph.parameters.get(name), *value)
                .map_err(|r| at(format!("set {name}: {r}")))?;
        }
        for name in &entry.fire {
            if graph.parameters.get(name) != Some(&Parameter::Trigger) {
                return Err(at(format!("fire {name}: not a trigger parameter")));
            }
        }
        for (machine, state) in &entry.travel {
            match graph.nodes.get(machine) {
                Some(AnimNode::StateMachine { states, .. }) if states.contains_key(state) => {}
                _ => {
                    return Err(at(format!(
                        "travel {machine} to {state}: no such machine state"
                    )));
                }
            }
        }
        Ok(())
    }

    fn check_sample(&self) -> Result<(), String> {
        if let Some(bone) = self.sample.bones.iter().find(|b| self.bone(b).is_none()) {
            return Err(format!("sample names no bone {bone}"));
        }
        let ticks = self.sample.ticks.iter().flatten();
        if let Some(tick) = ticks.clone().find(|t| !(1..=self.ticks).contains(*t)) {
            return Err(format!("sample tick {tick} is outside 1..={}", self.ticks));
        }
        self.check_align()
    }

    /// Alignment windows: inside 1..=ticks, `from ≤ to`, `1 ≤ lag < from`, not overlapping.
    fn check_align(&self) -> Result<(), String> {
        let mut windows = self.sample.align.clone();
        windows.sort_by_key(|a| a.from);
        for a in &windows {
            if a.from > a.to || a.to > self.ticks || a.lag == 0 || a.lag >= a.from {
                return Err(format!(
                    "align {}..={} lag {}: needs from ≤ to ≤ {} and 1 ≤ lag < from",
                    a.from, a.to, a.lag, self.ticks
                ));
            }
        }
        match windows.windows(2).find(|w| w[1].from <= w[0].to) {
            Some(w) => Err(format!(
                "align windows {}..={} and {}..={} overlap",
                w[0].from, w[0].to, w[1].from, w[1].to
            )),
            None => Ok(()),
        }
    }
}

/// A track's bone, times and values.
fn check_track(track: &TrackSpec, length: f32, known: impl Fn(&str) -> bool) -> Result<(), String> {
    let at = |reason: String| format!("track {} {:?}: {reason}", track.bone, track.path);
    if !known(&track.bone) {
        return Err(at("names no bone".into()));
    }
    let times = &track.times;
    if times.is_empty() || times.len() != track.values.len() {
        return Err(at("needs one value per key and at least one key".into()));
    }
    let increasing = times.windows(2).all(|w| w[0] < w[1]);
    if !increasing || times[0] < 0.0 || times[times.len() - 1] > length {
        return Err(at(format!(
            "times must be strictly increasing within 0..={length}"
        )));
    }
    let width = track.path.width();
    for v in &track.values {
        let unit_ok = track.path != TrackPath::Rotation || unit(v);
        if v.len() != width || v.iter().any(|x| !x.is_finite()) || !unit_ok {
            return Err(at(format!(
                "each value is {width} finite floats (rotations unit)"
            )));
        }
    }
    Ok(())
}

/// A set value against its parameter's declaration.
fn check_value(declared: Option<&Parameter>, value: ParamValue) -> Result<(), String> {
    match (declared, value) {
        (Some(Parameter::Float(_)), ParamValue::Number(v)) if v.is_finite() => Ok(()),
        (Some(Parameter::Int(_)), ParamValue::Number(v)) if v.fract() == 0.0 && fits_i32(v) => {
            Ok(())
        }
        (Some(Parameter::Bool(_)), ParamValue::Bool(_)) => Ok(()),
        (None, _) => Err("not a declared parameter".into()),
        (Some(p), v) => Err(format!("{v:?} doesn't fit {p:?}")),
    }
}

fn fits_i32(v: f64) -> bool {
    (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&v)
}

/// A quaternion within 1e-4 of unit length.
fn unit(q: &[f32]) -> bool {
    let len: f32 = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    q.len() == 4 && (len - 1.0).abs() < 1e-4
}

impl CurveSpec {
    /// Every rule [`OracleSpec::validate`] promises for a curve case.
    pub fn validate(&self) -> Result<(), String> {
        if self.points.len() < 2 || self.xs.is_empty() {
            return Err("a curve case needs two points and an x to sample".into());
        }
        let finite = self
            .points
            .iter()
            .flat_map(|p| [p.x, p.y, p.left, p.right])
            .chain(self.xs.iter().copied())
            .all(f32::is_finite);
        let increasing = self.points.windows(2).all(|w| w[0].x < w[1].x);
        if !finite || !increasing {
            return Err("curve points must be finite at strictly increasing x".into());
        }
        Ok(())
    }
}
