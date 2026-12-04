//! M5 5.5: the Godot sample's `AnimationTree` imported as `.animgraph.ron` version 2 and played
//! by `concordia-anim`, against what Godot 4.7 measured playing the authored tree
//! (`tests/fixtures/godot/oracle/anim_tree.json`, from `tools/godot-oracle/anim_tree.spec.json`).

use std::collections::BTreeMap;

use concordia_assets::read_animgraph;
use concordia_import_godot::map::anim::{ParameterAction, parameter_action};
use concordia_import_godot::text::GodotVariant;
use concordia_interchange::lower::PlannedContent;
use concordia_interchange::{LowerOptions, lower};
use concordia_tests::anim_oracle::{
    AlignSpec, BAR, CaseCheck, ParamValue, SampleSpec, ScriptEntry, TOLERANCE, TickSample,
    build_model, compare_poses, play_built,
};
use concordia_tests::godot_sample::{self, CHARACTER, ORACLE};
use concordia_tests::known_gap::{GateGaps, judge};
use concordia_tests::repo_root;
use serde::Deserialize;

/// The whole run's name in the known differences.
const CASE: &str = "godot_sample_tree";
/// The aligned steady walk's name in the known differences.
const STEADY: &str = "godot_sample_tree_steady_walk";
/// The spec the capture played.
const SPEC: &str = "tools/godot-oracle/anim_tree.spec.json";
/// The recorded by-design differences (a `GateGaps` file, as the graph cases' is).
const KNOWN: &str = "tests/fixtures/godot/anim_tree_known_differences.ron";

/// `anim_tree.spec.json`: Godot parameter paths set before their tick's advance.
#[derive(Debug, Deserialize)]
struct TreeSpec {
    fps: u32,
    ticks: u32,
    script: Vec<TreeEntry>,
    every: u32,
    /// Ticks of the walk after its cross-fade, before the one-shot: one input moving.
    steady: Window,
    #[serde(default)]
    align: Vec<AlignSpec>,
}

#[derive(Debug, Deserialize)]
struct Window {
    from: u32,
    to: u32,
}

#[derive(Debug, Deserialize)]
struct TreeEntry {
    tick: u32,
    set: BTreeMap<String, serde_json::Value>,
}

/// `anim_tree.json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeCapture {
    kind: String,
    case: String,
    godot: String,
    fps: u32,
    samples: Vec<TickSample>,
}

fn read<T: serde::de::DeserializeOwned>(rel: &str) -> T {
    let path = repo_root().join(rel);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The sample's graph as the import writes it.
fn imported_graph() -> concordia_assets::AnimGraph {
    let formats = concordia_app::import_formats();
    let godot = formats.iter().find(|f| f.name() == "godot").unwrap();
    let doc = godot.read(&godot_sample::root()).unwrap();
    let opts = LowerOptions::new("imported/godot", godot_sample::root(), "godot").unwrap();
    let plan = lower(&doc, &opts).unwrap();
    let text = plan
        .files
        .iter()
        .find(|f| f.path.ends_with(".animgraph.ron"))
        .and_then(|f| match &f.content {
            PlannedContent::Text(t) => Some(t.clone()),
            _ => None,
        })
        .expect("the sample's tree is written");
    read_animgraph(&text).unwrap()
}

/// A JSON value as the Godot variant the capture set.
fn variant(value: &serde_json::Value) -> GodotVariant {
    match value {
        serde_json::Value::Bool(b) => GodotVariant::Bool(*b),
        serde_json::Value::Number(n) if n.is_i64() => GodotVariant::Int(n.as_i64().unwrap()),
        serde_json::Value::Number(n) => GodotVariant::Float(n.as_f64().unwrap()),
        other => panic!("the spec sets {other}"),
    }
}

/// The spec's Godot parameter sets as the imported graph's parameters and triggers, through the
/// importer's own mapping.
fn script(spec: &TreeSpec) -> Vec<ScriptEntry> {
    spec.script
        .iter()
        .map(|e| {
            let mut entry = ScriptEntry {
                tick: e.tick,
                set: BTreeMap::new(),
                fire: Vec::new(),
                travel: BTreeMap::new(),
            };
            for (path, value) in &e.set {
                match parameter_action(path, &variant(value)) {
                    Some(ParameterAction::Bool(n, v)) => {
                        entry.set.insert(n, ParamValue::Bool(v));
                    }
                    Some(ParameterAction::Float(n, v)) => {
                        entry.set.insert(n, ParamValue::Number(f64::from(v)));
                    }
                    Some(ParameterAction::Int(n, v)) => {
                        entry.set.insert(n, ParamValue::Number(f64::from(v)));
                    }
                    Some(ParameterAction::Fire(n)) => entry.fire.push(n),
                    Some(ParameterAction::None) => {}
                    None => panic!("{path} = {value} maps onto no graph parameter"),
                }
            }
            entry
        })
        .collect()
}

/// The imported graph, played on the mannequin's imported skeleton and clips, against Godot.
fn check(spec: &TreeSpec, godot: &TreeCapture, ticks: impl Fn(u32) -> bool) -> CaseCheck {
    let graph = imported_graph();
    let bytes = std::fs::read(godot_sample::root().join(CHARACTER)).unwrap();
    let built = build_model(&bytes, |_| Ok(graph)).unwrap();
    let bones = godot.samples[0].bones.keys().cloned().collect();
    let wanted: Vec<u32> = godot
        .samples
        .iter()
        .map(|s| s.tick)
        .filter(|t| ticks(*t))
        .collect();
    let sample = SampleSpec {
        bones,
        ticks: Some(wanted.clone()),
        align: spec.align.clone(),
    };
    let ours = play_built(&built, spec.fps, spec.ticks, &script(spec), &sample).unwrap();
    let theirs: Vec<TickSample> = godot
        .samples
        .iter()
        .filter(|s| wanted.contains(&s.tick))
        .cloned()
        .collect();
    compare_poses(CASE, &theirs, &ours).unwrap()
}

/// Within 1e-4 of Godot until the first parameter change (clips, rest poses and the blend and
/// one-shot nodes as imported); the whole run is judged against the recorded by-design
/// differences (ADR-0282: switch timing).
#[test]
fn imported_tree_matches_godot_oracle() {
    for line in judge_imported_tree() {
        println!("{line}");
    }
}

/// The checks of [`imported_tree_matches_godot_oracle`] (shared with the M5 gate,
/// `m5_godot_anim`): panics on a miss, else the `known_gap::judge` line of each judged run.
pub(crate) fn judge_imported_tree() -> Vec<String> {
    let spec: TreeSpec = read(SPEC);
    let godot: TreeCapture = read(&format!("{ORACLE}/anim_tree.json"));
    assert_eq!(
        (godot.kind.as_str(), godot.case.as_str()),
        ("anim_tree", "anim_tree")
    );
    assert!(godot.godot.starts_with("4.7.2"), "{}", godot.godot);
    assert_eq!(godot.fps, spec.fps);
    assert_eq!(godot.samples.len() as u32, spec.ticks / spec.every);

    let first = spec.script.iter().map(|e| e.tick).min().unwrap();
    let settled = check(&spec, &godot, |t| t < first);
    assert!(
        settled.max_error <= TOLERANCE,
        "before any parameter changes: {}",
        settled.describe_worst()
    );

    // The machine's walk, cross-fade done, aligned by Godot's switch lag (ADR-0282 point 3).
    let steady = check(&spec, &godot, |t| {
        (spec.steady.from..=spec.steady.to).contains(&t)
    });
    let whole = check(&spec, &godot, |_| true);
    let text = std::fs::read_to_string(repo_root().join(KNOWN)).unwrap();
    let gaps = GateGaps::from_text(&text).unwrap();
    let bar = &gaps.bars[BAR];
    assert_eq!(bar.limit, TOLERANCE, "the plan's 1e-4");
    let (mut lines, mut failures) = (Vec::new(), Vec::new());
    for (case, check) in [(CASE, &whole), (STEADY, &steady)] {
        match judge(
            case,
            check.max_error,
            bar.limit,
            bar.software.get(case),
            gaps.margin,
        ) {
            Ok(line) => lines.push(line),
            Err(e) => failures.push(format!("{e}; worst: {}", check.describe_worst())),
        }
    }
    for case in bar.software.keys() {
        assert!(
            [CASE, STEADY].contains(&case.as_str()),
            "{KNOWN}: {case} names no check"
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    lines
}
