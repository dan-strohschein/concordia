//! The Godot oracle's Rust side (M13 13.0): each committed case in `tests/fixtures/anim/oracle/`
//! is rebuilt as engine content, played through `concordia-anim` as the engine plays it
//! (`BoundGraph::evaluate` at the fixed step) and compared with what Godot 4.7 measured, within
//! [`TOLERANCE`]. `just godot-oracle` (`tools/godot-oracle/`) makes the measured files; CI only
//! reads them.

mod build;
mod spec;

use std::collections::BTreeMap;
use std::path::PathBuf;

use concordia_anim::AnimGraphPlayer;
use concordia_anim::curve::{Curve, CurveKey, Interp, Tangent};
use concordia_assets::{AnimGraph, Parameter};
use serde::{Deserialize, Serialize};

pub use build::{Built, build, build_model, glb};
pub use spec::{
    AlignSpec, BoneSpec, ClipSpec, CurvePointSpec, CurveSpec, GraphSpec, OracleSpec, ParamValue,
    SampleSpec, ScriptEntry, TrackPath, TrackSpec, clip_ref,
};

use crate::known_gap::GateGaps;

/// The plan's bar: every sampled component within this of Godot's.
pub const TOLERANCE: f32 = 1e-4;
/// The bar's name in the known differences file.
pub const BAR: &str = "max_error";
/// Case files' folder, relative to the repository root.
pub const CASES: &str = "tests/fixtures/anim/oracle";
/// Recorded oracle/engine differences (a `GateGaps` file).
pub const KNOWN_DIFFERENCES: &str = "known_differences.ron";
const SPEC_SUFFIX: &str = ".spec.json";

/// What Godot measured for a case (`<case>.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum OracleOutput {
    /// Sampled bone poses.
    Graph(GraphOutput),
    /// Sampled curve values.
    Curve(CurveOutput),
}

/// A graph case's measured poses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphOutput {
    /// The case name.
    pub case: String,
    /// Godot's version string.
    pub godot: String,
    /// The recorded ticks, in order.
    pub samples: Vec<TickSample>,
}

/// The sampled bones after one tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TickSample {
    /// The tick (1-based).
    pub tick: u32,
    /// Local poses by bone name.
    pub bones: BTreeMap<String, BonePose>,
}

/// A bone's local pose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BonePose {
    /// Translation.
    pub t: [f32; 3],
    /// Rotation (xyzw).
    pub r: [f32; 4],
    /// Scale.
    pub s: [f32; 3],
}

/// How Godot's `Curve` stores tangents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TangentUnit {
    /// dy/dx.
    Slope,
    /// Degrees from the x axis.
    Degrees,
}

/// A curve case's measured values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveOutput {
    /// The case name.
    pub case: String,
    /// Godot's version string.
    pub godot: String,
    /// The points as Godot stored them.
    pub points: Vec<CurvePointSpec>,
    /// `Curve.sample` at each x.
    pub samples: Vec<CurveSample>,
    /// Which tangent reading reproduces the samples.
    pub tangent_unit: TangentUnit,
    /// The worst difference from a Hermite reading tangents as slopes.
    pub max_error_if_slopes: f64,
    /// The worst difference from a Hermite reading tangents as degrees.
    pub max_error_if_degrees: f64,
}

/// One curve sample.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveSample {
    /// Where.
    pub x: f32,
    /// Godot's value.
    pub y: f32,
}

/// The largest difference between one engine value and Godot's.
#[derive(Debug, Clone, PartialEq)]
pub struct Mismatch {
    /// The tick (curve cases: the sample's index).
    pub tick: u32,
    /// The bone (curve cases: `curve`).
    pub bone: String,
    /// The component, e.g. `rotation.z`.
    pub component: String,
    /// Godot's value.
    pub expected: f32,
    /// The engine's value.
    pub actual: f32,
}

/// One case checked: its largest difference and where it was.
#[derive(Debug, Clone, PartialEq)]
pub struct CaseCheck {
    /// The case.
    pub case: String,
    /// The largest absolute difference of any compared value (0 when all match exactly).
    pub max_error: f32,
    /// Where it was.
    pub worst: Option<Mismatch>,
}

impl CaseCheck {
    /// The worst difference as one line: case, tick, bone, component, expected and actual.
    pub fn describe_worst(&self) -> String {
        match &self.worst {
            Some(m) => format!(
                "{}: tick {} bone {} {}: expected {} (Godot), actual {} (error {})",
                self.case, m.tick, m.bone, m.component, m.expected, m.actual, self.max_error
            ),
            None => format!("{}: no values compared", self.case),
        }
    }

    fn record(&mut self, at: (u32, &str, &str), expected: f32, actual: f32) {
        let difference = (expected - actual).abs();
        let error = if difference.is_nan() {
            f32::INFINITY
        } else {
            difference
        };
        if self.worst.is_none() || error > self.max_error {
            self.max_error = error;
            self.worst = Some(Mismatch {
                tick: at.0,
                bone: at.1.to_owned(),
                component: at.2.to_owned(),
                expected,
                actual,
            });
        }
    }
}

/// The cases folder.
pub fn cases_dir() -> PathBuf {
    crate::repo_root().join(CASES)
}

/// Every committed case's name, sorted.
pub fn case_names() -> Result<Vec<String>, String> {
    let dir = cases_dir();
    let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|f| f.strip_suffix(SPEC_SUFFIX).map(str::to_owned))
        .collect();
    names.sort();
    Ok(names)
}

/// Case `name`'s spec.
pub fn load_spec(name: &str) -> Result<OracleSpec, String> {
    read_json(&format!("{name}{SPEC_SUFFIX}"))
}

/// What Godot measured for case `name`.
pub fn load_output(name: &str) -> Result<OracleOutput, String> {
    read_json(&format!("{name}.json")).map_err(|e| format!("{e} (run `just godot-oracle {name}`)"))
}

/// The recorded oracle/engine differences.
pub fn known_differences() -> Result<GateGaps, String> {
    let path = cases_dir().join(KNOWN_DIFFERENCES);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    GateGaps::from_text(&text)
}

fn read_json<T: serde::de::DeserializeOwned>(file: &str) -> Result<T, String> {
    if file.contains(['/', '\\']) {
        return Err(format!("case file {file:?} must be a bare name"));
    }
    let path = cases_dir().join(file);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Case `name` played by the engine and compared with Godot's measurement.
pub fn check_case(name: &str) -> Result<CaseCheck, String> {
    let at = |e: String| format!("case {name}: {e}");
    let spec = load_spec(name).map_err(at)?;
    spec.validate().map_err(at)?;
    match (spec, load_output(name).map_err(at)?) {
        (OracleSpec::Graph(spec), OracleOutput::Graph(godot)) => {
            check_graph(name, &spec, &godot).map_err(at)
        }
        (OracleSpec::Curve(spec), OracleOutput::Curve(godot)) => {
            compare_curve(name, &spec, &godot).map_err(at)
        }
        _ => Err(at("the spec's and the output's kinds differ".into())),
    }
}

/// Graph case `name` as `spec` describes it (tick alignment included), played and compared with
/// what Godot measured.
pub fn check_graph(name: &str, spec: &GraphSpec, godot: &GraphOutput) -> Result<CaseCheck, String> {
    let ours = play(spec)?;
    dump(name, &ours)?;
    compare_poses(name, &godot.samples, &ours)
}

/// With `CONCORDIA_ORACLE_DUMP=<dir>`, writes the engine's samples to `<dir>/<case>.engine.json`
/// (the same shape as Godot's) to investigate a difference.
fn dump(name: &str, ours: &[TickSample]) -> Result<(), String> {
    let Some(dir) = std::env::var_os("CONCORDIA_ORACLE_DUMP") else {
        return Ok(());
    };
    let path = PathBuf::from(dir).join(format!("{name}.engine.json"));
    let text = serde_json::to_string_pretty(ours).map_err(|e| format!("dump: {e}"))?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Plays a validated graph case through `concordia-anim`, sampling as the spec asks: each sample
/// is labelled with Godot's tick and holds the engine's pose at its aligned tick
/// ([`SampleSpec::engine_tick`]).
pub fn play(spec: &GraphSpec) -> Result<Vec<TickSample>, String> {
    let built = build(spec)?;
    play_built(&built, spec.fps, spec.ticks, &spec.script, &spec.sample)
}

/// Plays `built` at `fps` for `ticks` ticks with `script`, sampling as `sample` asks (bones by
/// name in the built skeleton): the graph cases' player, also used for imported graphs (M5 5.5).
pub fn play_built(
    built: &Built,
    fps: u32,
    ticks: u32,
    script: &[ScriptEntry],
    sample: &SampleSpec,
) -> Result<Vec<TickSample>, String> {
    if fps == 0 {
        return Err("fps must be positive".into());
    }
    let mut player = AnimGraphPlayer::new(built.file.clone());
    let mut state = built.bound.initial_state();
    let mut pose = built.skeleton.rest_pose();
    let dt = 1.0 / fps as f32;
    // Godot's random restart delay isn't reproducible, so cases use none and any seed will do.
    let entity = "018bcfe5-6800-7000-a424-6c55076b1380"
        .parse()
        .map_err(|e| format!("oracle entity id: {e}"))?;
    let seed = concordia_anim::GraphSeed::new([0; 32], entity);
    let wanted: Vec<u32> = (1..=ticks).filter(|t| sample.sampled(*t)).collect();
    let mut poses = BTreeMap::new();
    for tick in 1..=ticks {
        for entry in script.iter().filter(|e| e.tick == tick) {
            apply(entry, &built.graph, &mut player);
        }
        built
            .bound
            .evaluate(
                dt,
                &seed,
                &mut player,
                &mut state,
                &built.skeleton,
                &mut pose,
            )
            .map_err(|e| format!("tick {tick}: {e}"))?;
        if wanted.iter().any(|g| sample.engine_tick(*g) == tick) {
            poses.insert(tick, pose.clone());
        }
    }
    wanted
        .iter()
        .map(|g| {
            let at = sample.engine_tick(*g);
            let pose = poses
                .get(&at)
                .ok_or(format!("no engine pose at tick {at}"))?;
            Ok(sampled(&built.skeleton, sample, *g, pose))
        })
        .collect()
}

/// A script entry's sets, triggers and travel on the player (types from the graph).
pub fn apply(entry: &ScriptEntry, graph: &AnimGraph, player: &mut AnimGraphPlayer) {
    for (name, value) in &entry.set {
        let key = name.clone();
        match (graph.parameters.get(name), *value) {
            (Some(Parameter::Float(_)), ParamValue::Number(v)) => {
                player.floats.insert(key, v as f32);
            }
            (Some(Parameter::Int(_)), ParamValue::Number(v)) => {
                player.ints.insert(key, v as i32);
            }
            (Some(Parameter::Bool(_)), ParamValue::Bool(v)) => {
                player.bools.insert(key, v);
            }
            other => debug_assert!(false, "validated: {name} {other:?}"),
        }
    }
    player.triggers.extend(entry.fire.iter().cloned());
    player
        .travel
        .extend(entry.travel.iter().map(|(m, s)| (m.clone(), s.clone())));
}

fn sampled(
    skeleton: &concordia_anim::Skeleton,
    sample: &SampleSpec,
    tick: u32,
    pose: &concordia_anim::Pose,
) -> TickSample {
    let bones = sample
        .bones
        .iter()
        .filter_map(|name| {
            let b = pose.bones.get(skeleton.index_of(name)?)?;
            let pose = BonePose {
                t: b.translation.to_array(),
                r: b.rotation.to_array(),
                s: b.scale.to_array(),
            };
            Some((name.clone(), pose))
        })
        .collect();
    TickSample { tick, bones }
}

/// Every engine value against Godot's; rotations q and −q are equal.
pub fn compare_poses(
    case: &str,
    godot: &[TickSample],
    ours: &[TickSample],
) -> Result<CaseCheck, String> {
    if godot.len() != ours.len() {
        return Err(format!(
            "Godot recorded {} ticks, the engine {}",
            godot.len(),
            ours.len()
        ));
    }
    let mut check = CaseCheck {
        case: case.to_owned(),
        max_error: 0.0,
        worst: None,
    };
    for (g, o) in godot.iter().zip(ours) {
        if g.tick != o.tick || g.bones.keys().ne(o.bones.keys()) {
            return Err(format!(
                "tick {}: Godot and the engine sampled different things",
                g.tick
            ));
        }
        for (bone, gp) in &g.bones {
            compare_bone(&mut check, g.tick, bone, gp, &o.bones[bone]);
        }
    }
    Ok(check)
}

fn compare_bone(check: &mut CaseCheck, tick: u32, bone: &str, godot: &BonePose, ours: &BonePose) {
    const XYZW: [&str; 4] = ["x", "y", "z", "w"];
    let dot: f32 = godot.r.iter().zip(&ours.r).map(|(a, b)| a * b).sum();
    let r = if dot < 0.0 {
        ours.r.map(|v| -v)
    } else {
        ours.r
    };
    let parts: [(&str, &[f32], &[f32]); 3] = [
        ("translation", &godot.t, &ours.t),
        ("rotation", &godot.r, &r),
        ("scale", &godot.s, &ours.s),
    ];
    for (part, g, o) in parts {
        for (i, (e, a)) in g.iter().zip(o).enumerate() {
            let component = format!("{part}.{}", XYZW[i]);
            check.record((tick, bone, &component), *e, *a);
        }
    }
}

/// `concordia-anim`'s cubic curve, with the stored tangents as `Tangent::User` slopes, against
/// Godot's `Curve.sample`.
pub fn compare_curve(
    case: &str,
    spec: &CurveSpec,
    godot: &CurveOutput,
) -> Result<CaseCheck, String> {
    let keys = spec
        .points
        .iter()
        .map(|p| CurveKey {
            x: p.x,
            value: p.y,
            interp: Interp::Cubic,
            tangent: Tangent::User(p.left, p.right),
        })
        .collect();
    let curve = Curve::new(keys).map_err(|e| format!("curve: {e}"))?;
    let mut check = CaseCheck {
        case: case.to_owned(),
        max_error: 0.0,
        worst: None,
    };
    for (i, s) in godot.samples.iter().enumerate() {
        let index = u32::try_from(i).unwrap_or(u32::MAX);
        check.record(
            (index, "curve", &format!("y at x = {}", s.x)),
            s.y,
            curve.sample(s.x),
        );
    }
    Ok(check)
}
