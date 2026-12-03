//! M13 gate (`just gate-tests M13`, the plan's "Milestone gate (amended)"): Godot's advanced
//! `AnimationTree` features in `.animgraph.ron` version 2, on M12's mannequin (`rig_fixtures`,
//! `write_glb_model`) in a copy of `examples/m12-rig`, with the graphs in `tests/fixtures/anim/m13/`.
//!
//! 1. Format: the gate graph round-trips canonically at version 2 and uses every new field; every
//!    version 1 file migrates. Its poses are `concordia-anim`'s `v1_graphs_keep_their_sampled_poses`
//!    (13.1's baseline harness), which `just gate-tests M13` runs by name.
//! 2. Semantics: every oracle case matches Godot within 1e-4, or is a by-design difference that
//!    cites ADR-0282.
//! 3. Determinism: a 100-character crowd steered only by scene data hashes the same at 1, 3 and 8
//!    threads, and its replay verifies.
//! 4. Errors: each invalid graph's import error names its node (and transition and column).
//! 5. Agents: an MCP session imports, steers, steps and inspects the gate graph.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use concordia_assets::{AnimGraph, AnimGraphError, AnimNode, read_animgraph, write_animgraph};
use concordia_tests::anim_oracle::{self, TOLERANCE};
use concordia_tests::bins::concordia_mcp_bin;
use concordia_tests::known_gap::judge;
use concordia_tests::mcp_client::McpClient;
use concordia_tests::repo_root;
use concordia_tests::rig_gate::{MANNEQUIN_SKIN, RigGate, project_copy};
use serde_json::{Value, json};

/// The gate's fixtures.
const FIXTURES: &str = "tests/fixtures/anim/m13";
/// The gate graph's file name (it and its sidecar).
const GRAPH_FILE: &str = "gate.animgraph.ron";
/// Where the gate graph sits in the project.
const GRAPH: &str = "assets/anim/graphs/gate.animgraph.ron";
/// The gate graph's committed id (its sidecar).
const GRAPH_ID: &str = "asset:01a24d13-6b00-7a00-8d13-000000000601";
/// The crowd's scene, written by the gate in its project copy.
const CROWD: &str = "scenes/m13_crowd.scene.ron";
/// Characters in the crowd.
const CROWD_SIZE: usize = 100;
/// Ticks the crowd plays, and the ticks between hashes and replay checkpoints.
const CROWD_TICKS: u32 = 600;
const CHECK_EVERY: u32 = 60;
/// The gate graph's nodes in name order (the index of each in `AnimGraphState.nodes`).
const NODES: [&str; 8] = [
    "arms", "body", "idle", "moves", "pace", "seeking", "stride", "walk",
];
/// The machine's states in name order (`NodeState.current`).
const BUSY: u64 = 0;
const CALM: u64 = 1;

/// Version 1 inputs (2.4.3's format, frozen: the Lamplight graphs' copies from before 13.6c rewrote
/// the game's files at version 2), and the baseline's name for each (`tests/fixtures/anim/v1-baseline/<name>.json`).
const V1_FILES: [(&str, &str); 4] = [
    (
        "tests/fixtures/character/character.animgraph.ron",
        "character",
    ),
    (
        "tests/fixtures/anim/v1/lamplighter.animgraph.ron",
        "lamplighter",
    ),
    (
        "tests/fixtures/anim/v1/townsfolk.animgraph.ron",
        "townsfolk",
    ),
    (
        "tests/fixtures/anim/v1-baseline/loops.animgraph.ron",
        "loops",
    ),
];

/// The oracle cases each M13 feature step committed (13.0's cases for existing features are
/// walked too): every one must be present.
const FEATURE_CASES: [&str; 11] = [
    "curve_fades",
    "switch_alignment",
    "one_shot_requests",
    "additive_one_shot",
    "additive_one_shot_scale",
    "transition_extras",
    "state_machine_expressions",
    "state_machine_auto_chain",
    "state_machine_travel_chain",
    "time_seek_looping",
    "time_seek_clamped",
];

fn fixture(name: &str) -> PathBuf {
    repo_root().join(FIXTURES).join(name)
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A copy of `examples/m12-rig` holding the gate graph and its sidecar.
fn gate_project() -> tempfile::TempDir {
    let dir = project_copy();
    let to = dir.path().join(GRAPH);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    for name in [GRAPH_FILE.to_owned(), format!("{GRAPH_FILE}.import.ron")] {
        let target = to.with_file_name(&name);
        std::fs::copy(fixture(&name), &target).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    dir
}

/// An engine on `root` at `threads` (default if none) with the gate graph imported.
fn engine(root: &Path, threads: Option<usize>) -> RigGate {
    let mut gate = RigGate::open_in(root, threads);
    let imported = gate.ok("asset.import", json!({"path": GRAPH}));
    assert_eq!(
        format!("asset:{}", imported["id"].as_str().unwrap()),
        GRAPH_ID,
        "the sidecar's id"
    );
    gate
}

/// The graph's JSON form (field presence and values checked without struct literals).
fn graph_json(graph: &AnimGraph) -> Value {
    serde_json::to_value(graph).expect("a graph serializes")
}

/// Node `name`'s variant body in a graph's JSON form.
fn node<'a>(graph: &'a Value, name: &str) -> &'a Value {
    let node = &graph["nodes"][name];
    let Value::Object(map) = node else {
        panic!("no node {name} in {graph}")
    };
    map.values().next().expect("a variant")
}

/// Item 1a: the gate graph is canonical version 2 text that reads back equal, and it sets every
/// field M13 added away from its default (so the session and the crowd exercise each one).
#[test]
fn m13_gate_graph_round_trips_canonically_at_v2_and_uses_every_new_feature() {
    let text = read(&fixture(GRAPH_FILE));
    let graph = read_animgraph(&text).unwrap_or_else(|e| panic!("{GRAPH_FILE}: {e}"));
    assert_eq!(graph.version, 2);
    let written = write_animgraph(&graph).unwrap();
    assert_eq!(written, text, "{GRAPH_FILE} is canonical");
    assert_eq!(read_animgraph(&written).unwrap(), graph, "it reads back");

    let names: Vec<&str> = graph.nodes.keys().map(String::as_str).collect();
    assert_eq!(names, NODES, "the node order the gate's state indices use");
    let json = graph_json(&graph);
    let body = node(&json, "body");
    for (field, want) in [
        ("abort", json!("stop")),
        ("fade_out_request", json!("ease")),
        ("autorestart", json!(true)),
        ("autorestart_delay", json!(0.5)),
        ("autorestart_random_delay", json!(1.0)),
        ("mix", json!("Add")),
        ("fade_out_curve", json!("ExpOut")),
    ] {
        assert_eq!(body[field], want, "body.{field}: {body}");
    }
    assert!(body["fade_in_curve"]["Curve"].is_array(), "{body}");
    let pace = node(&json, "pace");
    assert_eq!(pace["allow_transition_to_self"], true);
    assert_eq!(pace["request"], "again");
    assert!(
        pace["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["auto_advance"] == true),
        "{pace}"
    );
    let seeking = node(&json, "seeking");
    assert_eq!(
        (&seeking["seek_request"], &seeking["explicit_elapse"]),
        (&json!("seek"), &json!(false))
    );
    let moves = node(&json, "moves");
    assert_eq!(moves["max_transitions_per_tick"], 2, "{moves}");
    let transitions = moves["transitions"].as_array().unwrap();
    assert!(transitions[0]["expression"].is_string(), "{moves}");
    assert!(transitions[0]["curve"]["Curve"].is_array(), "{moves}");
    assert_eq!(transitions[1]["switch"], "AtEnd");
    assert_eq!(transitions[1]["trigger_time"], json!(0.1f32));
    assert!(transitions[1]["expression"].is_string(), "{moves}");
}

/// Item 1b: every version 1 file migrates on read to version 2, keeping 2.4.3's behaviour by data
/// (ADR-0281): loop ends break everywhere, a one-shot's `curve` becomes both fade curves; and its
/// version 2 text reads back equal. Its poses are 13.1's baseline (see the module doc).
#[test]
fn m13_v1_files_migrate_to_version_2() {
    let found: BTreeSet<String> = ["tests/fixtures/character", "tests/fixtures/anim/v1"]
        .iter()
        .flat_map(|dir| std::fs::read_dir(repo_root().join(dir)).unwrap())
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with(".animgraph.ron"))
        .map(|p| {
            p.strip_prefix(repo_root())
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let listed: BTreeSet<String> = V1_FILES.iter().map(|(f, _)| (*f).to_owned()).collect();
    assert!(
        found.is_subset(&listed),
        "every version 1 fixture has a baseline: {found:?}"
    );
    for (file, baseline) in V1_FILES {
        let text = read(&repo_root().join(file));
        assert!(!text.contains("version:"), "{file} is version 1");
        let graph = read_animgraph(&text).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(graph.version, 2, "{file}");
        assert_migrated(file, &graph);
        let v2 = write_animgraph(&graph).unwrap();
        assert!(v2.contains("version: 2"), "{file}");
        assert_eq!(read_animgraph(&v2).unwrap(), graph, "{file} round-trips");
        let path = repo_root().join(format!("tests/fixtures/anim/v1-baseline/{baseline}.json"));
        let recorded: Value = serde_json::from_str(&read(&path)).unwrap();
        assert_eq!(recorded["graph"], file, "{baseline}.json records {file}");
    }
}

/// Asserts `graph` (a migrated version 1 file) breaks every loop end and fades each one-shot by
/// one curve, as version 1 did.
fn assert_migrated(file: &str, graph: &AnimGraph) {
    for (name, node) in &graph.nodes {
        match node {
            AnimNode::OneShot {
                fade_in_curve,
                fade_out_curve,
                break_loop_at_end,
                ..
            } => {
                assert!(*break_loop_at_end, "{file}: {name}");
                assert_eq!(fade_in_curve, fade_out_curve, "{file}: {name}");
            }
            AnimNode::Transition { inputs, .. } => {
                assert!(inputs.iter().all(|i| i.break_loop_at_end), "{file}: {name}");
            }
            AnimNode::StateMachine { transitions, .. } => {
                assert!(
                    transitions.iter().all(|t| t.break_loop_at_end),
                    "{file}: {name}"
                );
            }
            _ => {}
        }
    }
}

/// Item 2: every oracle case (`tests/fixtures/anim/oracle/`) matches Godot 4.7.2 within 1e-4, or
/// is a known difference within its record that cites ADR-0282 (by design: animation semantics
/// follow Unreal); each feature step's cases are there, and no difference names a missing case.
#[test]
fn m13_every_oracle_case_matches_godot_or_is_a_cited_difference() {
    let names = anim_oracle::case_names().unwrap();
    for want in FEATURE_CASES {
        assert!(names.iter().any(|n| n == want), "no oracle case {want}");
    }
    let gaps = anim_oracle::known_differences().unwrap();
    let bar = gaps.bar(anim_oracle::BAR).unwrap();
    assert_eq!(bar.limit, TOLERANCE, "the plan's 1e-4");
    for (case, gap) in &bar.software {
        assert!(
            names.contains(case),
            "known difference {case} names no case"
        );
        assert!(
            gap.plan.starts_with("by design (ADR-0282 point"),
            "known difference {case} doesn't cite ADR-0282: {}",
            gap.plan
        );
    }
    let mut failures = Vec::new();
    for name in &names {
        let check = anim_oracle::check_case(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let gap = bar.software.get(name);
        match judge(name, check.max_error, TOLERANCE, gap, gaps.margin) {
            Ok(line) => println!("{line}"),
            Err(why) => failures.push(format!("{why}\n  worst: {}", check.describe_worst())),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// One crowd character's scene data: its parameters and the triggers it starts with.
#[derive(Debug, Clone, PartialEq)]
struct Walker {
    energy: f32,
    mood: i32,
    pick: i32,
    seek: f32,
    wave: bool,
}

/// Character `i`'s parameters, spread so every branch of the graph plays somewhere: calm, busy
/// and both back and forth (energy), the expression's integer division gating (mood 4 and 5 make
/// it false), either first input, a pending seek or none, and the shot started or not.
fn walker(i: usize) -> Walker {
    Walker {
        energy: [0.3, 0.6, 0.75, 0.95][i % 4],
        mood: 1 + (i / 4 % 5) as i32,
        pick: (i % 2) as i32,
        seek: if i.is_multiple_of(3) {
            -1.0
        } else {
            (i % 7) as f32 * 0.2
        },
        wave: i % 3 != 2,
    }
}

/// Character `i`'s components: a mannequin skin playing the gate graph, on a 10 × 10 grid.
fn walker_components(i: usize) -> Value {
    let w = walker(i);
    let triggers: Vec<&str> = if w.wave { vec!["wave"] } else { Vec::new() };
    json!({
        "Name": format!("Walker {i:03}"),
        "Transform": {
            "translation": [(i % 10) as f32 * 1.2 - 5.4, 0.0, (i / 10) as f32 * 1.2 - 5.4],
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "scale": [1.0, 1.0, 1.0],
        },
        "Skinned": {"skin": MANNEQUIN_SKIN},
        "AnimGraphPlayer": {
            "graph": GRAPH_ID,
            "floats": {"energy": w.energy, "seek": w.seek},
            "ints": {"mood": w.mood, "pick": w.pick},
            "triggers": triggers,
        },
    })
}

/// A project copy holding the crowd's scene (the gate graph, 100 walkers; scene data only).
fn crowd_project() -> tempfile::TempDir {
    let dir = gate_project();
    let mut gate = engine(dir.path(), None);
    gate.ok(
        "scene.new",
        json!({"path": CROWD, "name": "M13 crowd", "discard": true}),
    );
    for i in 0..CROWD_SIZE {
        gate.ok("entity.spawn", json!({"components": walker_components(i)}));
    }
    gate.ok("scene.save", json!({}));
    dir
}

/// An engine on the crowd at `threads`, its scene open.
fn crowd_engine(root: &Path, threads: usize) -> RigGate {
    let mut gate = engine(root, Some(threads));
    gate.ok("scene.open", json!({"path": CROWD, "discard": true}));
    gate
}

/// The play world's hashes every `CHECK_EVERY` ticks over the crowd's run.
fn crowd_hashes(gate: &mut RigGate) -> Vec<String> {
    (0..CROWD_TICKS / CHECK_EVERY)
        .map(|_| gate.step(CHECK_EVERY))
        .collect()
}

/// Every walker's graph state and player in the play world, by name.
fn walkers(gate: &mut RigGate) -> BTreeMap<String, (Value, Value)> {
    gate.rows("play", &["AnimGraphPlayer", "AnimGraphState", "Name"])
        .into_iter()
        .map(|row| {
            let id = row["id"].clone();
            let got = gate.ok("entity.get", json!({"id": id, "world": "play"}));
            let c = &got["components"];
            (
                c["Name"].as_str().expect("a name").to_owned(),
                (c["AnimGraphState"].clone(), c["AnimGraphPlayer"].clone()),
            )
        })
        .collect()
}

/// What the crowd did by the end of its run: each feature played somewhere.
fn assert_crowd_used_every_feature(gate: &mut RigGate) {
    let all = walkers(gate);
    assert_eq!(all.len(), CROWD_SIZE, "every walker plays");
    let state = |s: &Value, node: &str| {
        let i = NODES.iter().position(|n| *n == node).unwrap();
        s["nodes"][i].clone()
    };
    let mut restarted = 0;
    let mut shots = BTreeSet::new();
    let (mut busy, mut calm, mut advanced) = (0, 0, 0);
    for (i, (name, (s, player))) in all.iter().enumerate() {
        let w = walker(i);
        let body = state(s, "body");
        let fires = body["fires"].as_u64().unwrap_or(0);
        if w.wave {
            assert!(fires >= 1, "{name} fired its shot: {body}");
        } else {
            assert_eq!(fires, 0, "{name} never fired: {body}");
        }
        if fires >= 2 {
            restarted += 1;
            shots.insert((
                fires,
                body["time"].to_string(),
                body["restart_in"].to_string(),
            ));
        }
        match state(s, "moves")["current"].as_u64() {
            Some(BUSY) => busy += 1,
            Some(CALM) => calm += 1,
            other => panic!("{name}: state {other:?}"),
        }
        if player["ints"]["pick"].as_i64() != Some(i64::from(w.pick)) {
            advanced += 1;
        }
    }
    assert!(restarted >= 10, "{restarted} walkers autorestarted");
    assert!(
        shots.len() * 2 >= restarted,
        "random delays spread the restarts: {} distinct of {restarted}",
        shots.len()
    );
    assert!(busy > 0 && calm > 0, "{busy} busy, {calm} calm");
    assert!(advanced > 0, "auto-advance wrote `pick` back");
}

/// Item 3a: the crowd (autorestart with random delays, advance expressions, auto-advance, a
/// TimeSeek and an additive shot, steered only by its scene's parameters and initial triggers;
/// ADR-0075, G11) hashes the same every 60 ticks at 1, 3 and 8 threads, and plays every feature.
#[test]
fn m13_crowd_hashes_match_at_1_3_and_8_threads() {
    let dir = crowd_project();
    let mut first = crowd_engine(dir.path(), 1);
    let want = crowd_hashes(&mut first);
    assert_crowd_used_every_feature(&mut first);
    drop(first);
    for threads in [3, 8] {
        let mut gate = crowd_engine(dir.path(), threads);
        assert_eq!(crowd_hashes(&mut gate), want, "{threads} threads");
    }
}

/// Item 3b: the crowd's recording replays and verifies at 1 and 8 threads.
#[test]
fn m13_crowd_replay_verifies() {
    const REPLAY: &str = "replays/m13_crowd.replay.ron";
    let dir = crowd_project();
    let recorded = {
        let mut gate = crowd_engine(dir.path(), 3);
        gate.ok(
            "replay.record",
            json!({"path": REPLAY, "checkpoint_every": CHECK_EVERY}),
        );
        let hash = gate.step(CROWD_TICKS);
        gate.ok("replay.record", json!({"action": "stop"}));
        hash
    };
    for threads in [1, 8] {
        let mut gate = crowd_engine(dir.path(), threads);
        let run = gate.ok("replay.run", json!({"path": REPLAY}));
        assert_eq!(run["ok"], true, "{threads} threads: {run}");
        assert_eq!(
            run["matched"],
            CROWD_TICKS / CHECK_EVERY + 1,
            "{threads} threads: {run}"
        );
        assert_eq!(run["world_hash"], recorded.as_str(), "{threads} threads");
    }
}

/// An invalid graph and what its error must name.
struct Invalid {
    file: &'static str,
    node: &'static str,
    /// The transition's index and the expression's 1-based column, for expressions.
    expression: Option<(usize, usize)>,
    /// Further text the error must hold (the field, input or transition at fault).
    says: &'static str,
}

/// One invalid fixture per new field or rule (`tests/fixtures/anim/m13/invalid/`).
const INVALID: [Invalid; 12] = [
    Invalid {
        file: "bad_fade_curve",
        node: "body",
        expression: None,
        says: "fade_in_curve",
    },
    Invalid {
        file: "bad_abort_parameter",
        node: "body",
        expression: None,
        says: "abort",
    },
    Invalid {
        file: "bad_autorestart_delay",
        node: "body",
        expression: None,
        says: "autorestart_delay",
    },
    Invalid {
        file: "v1_additive_one_shot",
        node: "body",
        expression: None,
        says: "add `version: 2`",
    },
    Invalid {
        file: "bad_transition_request",
        node: "pace",
        expression: None,
        says: "request",
    },
    Invalid {
        file: "bad_auto_advance_input",
        node: "pace",
        expression: None,
        says: "input 1",
    },
    Invalid {
        file: "bad_time_seek",
        node: "seeking",
        expression: None,
        says: "must be a Float",
    },
    Invalid {
        file: "bad_trigger_time",
        node: "moves",
        expression: None,
        says: "transition 1",
    },
    Invalid {
        file: "bad_max_transitions",
        node: "moves",
        expression: None,
        says: "max_transitions_per_tick",
    },
    Invalid {
        file: "bad_expression_syntax",
        node: "moves",
        expression: Some((1, 10)),
        says: "expression",
    },
    Invalid {
        file: "bad_expression_unknown",
        node: "moves",
        expression: Some((1, 13)),
        says: "enrgy",
    },
    Invalid {
        file: "bad_expression_type",
        node: "moves",
        expression: Some((1, 12)),
        says: "expression",
    },
];

/// Whether `err` names `node`: a validation error by its node, or a schema error (a value out of
/// a field's range, a field version 1 doesn't have) by its path, `"/nodes/<node>/..."`.
fn names_node(err: &AnimGraphError, node: &str) -> bool {
    match err {
        AnimGraphError::Parse(message) => message.contains(&format!("\"/nodes/{node}/")),
        _ => err.node() == Some(node) && err.to_string().contains(&format!("node {node:?}")),
    }
}

/// Item 4: each invalid fixture is refused by `asset.import` with an error that names its node,
/// and for an expression the transition and the 1-based column; reading it gives the same error.
#[test]
fn m13_invalid_graphs_name_their_node_transition_and_column() {
    let dir = gate_project();
    let folder = dir.path().join("assets/anim/invalid");
    std::fs::create_dir_all(&folder).unwrap();
    let mut gate = RigGate::open_in(dir.path(), None);
    let listed: BTreeSet<String> = INVALID.iter().map(|c| c.file.to_owned()).collect();
    let on_disk: BTreeSet<String> = std::fs::read_dir(fixture("invalid"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .map(|n| n.trim_end_matches(".animgraph.ron").to_owned())
        .collect();
    assert_eq!(listed, on_disk, "every invalid fixture is checked");
    let mut failures = Vec::new();
    for case in &INVALID {
        let name = format!("{}.animgraph.ron", case.file);
        let text = read(&fixture(&format!("invalid/{name}")));
        let err = match read_animgraph(&text) {
            Ok(_) => {
                failures.push(format!("{name}: read without an error"));
                continue;
            }
            Err(e) => e,
        };
        let message = err.to_string();
        let mut want = vec![case.says.to_owned()];
        if let Some((index, column)) = case.expression {
            want.push(format!("transition {index}"));
            want.push(format!("column {column}"));
        }
        if !names_node(&err, case.node) {
            failures.push(format!(
                "{name}: doesn't name node {:?}: {message}",
                case.node
            ));
        }
        for part in &want {
            if !message.contains(part.as_str()) {
                failures.push(format!("{name}: {message:?} doesn't say {part:?}"));
            }
        }
        std::fs::write(folder.join(&name), &text).unwrap();
        let path = format!("assets/anim/invalid/{name}");
        match gate.call("asset.import", json!({"path": path})) {
            Ok(got) => failures.push(format!("{name}: imported {got}")),
            Err(e) if !e.message.contains(&message) => {
                failures.push(format!(
                    "{name}: import says {:?}, not {message:?}",
                    e.message
                ));
            }
            Err(_) => {}
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The agent session's server, the character it steers and the tools it calls.
struct Session {
    client: McpClient,
    entity: Value,
}

impl Session {
    async fn tool(&self, name: &str, args: Value) -> Value {
        self.client
            .call(name, args.clone())
            .await
            .unwrap_or_else(|e| panic!("{name} {args}: {}", e.text))
    }

    /// A play-world patch of the character's `AnimGraphPlayer` (seen by the next tick).
    async fn patch(&self, patch: Value) {
        self.tool(
            "component_patch",
            json!({"entity": self.entity, "component": "AnimGraphPlayer", "patch": patch,
                "world": "play"}),
        )
        .await;
    }

    async fn step(&self, ticks: u32) {
        self.tool("sim_step", json!({"ticks": ticks})).await;
    }

    async fn inspect(&self) -> Value {
        self.tool("anim_inspect", json!({"entity": self.entity}))
            .await
    }

    /// Node `name`'s report.
    async fn node(&self, name: &str) -> Value {
        let report = self.inspect().await;
        report["graph"]["nodes"]
            .as_array()
            .and_then(|n| n.iter().find(|n| n["name"] == name).cloned())
            .unwrap_or_else(|| panic!("no node {name} in {report}"))
    }

    /// Parameter `name`'s effective value.
    async fn parameter(&self, name: &str) -> Value {
        let report = self.inspect().await;
        report["graph"]["parameters"]
            .as_array()
            .and_then(|p| p.iter().find(|p| p["name"] == name).cloned())
            .unwrap_or_else(|| panic!("no parameter {name} in {report}"))["value"]
            .clone()
    }

    /// Steps one tick at a time, at most `max`, until node `name`'s report satisfies `done`;
    /// returns the ticks taken and the report.
    async fn until(&self, name: &str, max: u32, done: impl Fn(&Value) -> bool) -> (u32, Value) {
        for tick in 1..=max {
            self.step(1).await;
            let report = self.node(name).await;
            if done(&report) {
                return (tick, report);
            }
        }
        panic!(
            "{name}: not reached in {max} ticks: {}",
            self.node(name).await
        )
    }
}

fn number(v: &Value) -> f32 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}")) as f32
}

/// Item 5: an MCP session (the server process, as an agent's harness drives it; modelled on M12's
/// `m12_rig_authoring_session_…`) imports the gate graph, puts it on the mannequin, steers it with
/// play-world `component_patch`, steps it with `sim_step` and reads every new field through
/// `anim_inspect`: transition to self, an int division by zero, auto-advance and its write-back,
/// an advance expression, the seek and its reset, the machine's remaining time, and the additive
/// one-shot's fires, autorestart, fade-out request and abort.
#[tokio::test(flavor = "multi_thread")]
async fn m13_agent_session_steers_and_inspects_every_feature() {
    let dir = gate_project();
    let root = dir.path().to_str().unwrap();
    let args = [
        "--project",
        root,
        "--actor",
        "agent:m13-gate",
        "--deterministic-ids",
        "13",
    ];
    let client = McpClient::spawn(&concordia_mcp_bin(), &args)
        .await
        .expect("the server starts");
    let mut s = Session {
        client,
        entity: Value::Null,
    };
    s.tool("scene_open", json!({"path": "scenes/mannequin.scene.ron"}))
        .await;
    let rows = s
        .tool(
            "query_run",
            json!({"with": ["Skinned"], "select": ["Name"], "world": "edit"}),
        )
        .await;
    s.entity = rows["rows"][0]["id"].clone();
    let imported = s.tool("asset_import", json!({"path": GRAPH})).await;
    assert_eq!(
        format!("asset:{}", imported["id"].as_str().unwrap()),
        GRAPH_ID
    );
    s.tool(
        "component_set",
        json!({"entity": s.entity, "component": "AnimGraphPlayer", "value": {"graph": GRAPH_ID}}),
    )
    .await;

    // The first tick: every new field reads its start.
    s.step(1).await;
    let body = s.node("body").await;
    assert_eq!(body["kind"], "OneShot");
    assert_eq!(
        (&body["mix"], &body["active"], &body["fires"]),
        (&json!("Add"), &json!(false), &json!(0)),
        "{body}"
    );
    assert_eq!(
        (&body["restart_in"], &body["fading_out"]),
        (&Value::Null, &json!(false)),
        "{body}"
    );
    let moves = s.node("moves").await;
    assert_eq!(moves["current"], "calm", "{moves}");
    assert_eq!(moves["max_transitions_per_tick"], 2, "{moves}");
    let calm_to_busy = &moves["expressions"][0];
    assert_eq!(
        (
            &calm_to_busy["transition"],
            &calm_to_busy["to"],
            &calm_to_busy["result"]
        ),
        (&json!(0), &json!("busy"), &json!(false)),
        "{moves}"
    );
    assert_eq!(calm_to_busy["expression_error"], Value::Null, "{moves}");
    let seeking = s.node("seeking").await;
    assert_eq!(
        (&seeking["seek_request"], &seeking["explicit_elapse"]),
        (&json!(-1.0), &json!(false)),
        "{seeking}"
    );
    let pace = s.node("pace").await;
    assert_eq!(
        (&pace["current"], &pace["pending"]),
        (&json!("idle"), &Value::Null)
    );

    // Transition to self: the `again` request restarts the idle input.
    s.step(20).await;
    let before = number(&s.node("idle").await["clip"]["time"]);
    s.patch(json!({"triggers": ["again"]})).await;
    s.step(1).await;
    let after = number(&s.node("idle").await["clip"]["time"]);
    assert!(
        after < before && after <= 1.5 / 60.0,
        "restarted: {before} → {after}"
    );

    // An int division by zero makes the expression false for the tick, and says why.
    s.patch(json!({"floats": {"energy": 0.7}, "ints": {"mood": 0}}))
        .await;
    s.step(1).await;
    let moves = s.node("moves").await;
    let calm_to_busy = &moves["expressions"][0];
    assert_eq!(calm_to_busy["result"], false, "{moves}");
    assert!(calm_to_busy["expression_error"].is_string(), "{moves}");
    assert_eq!(moves["current"], "calm");

    // Auto-advance asks for the walk as the idle ends and writes `pick` back; the expression
    // (`pick == 1` now) takes the machine to busy, where the seek lands the stride on 0.4 s.
    s.patch(json!({"ints": {"mood": 1}, "floats": {"seek": 0.4}}))
        .await;
    let (_, pace) = s.until("pace", 60, |n| n["pending"] == json!("walk")).await;
    assert_eq!(pace["current"], "idle", "{pace}");
    assert_eq!(s.parameter("pick").await, json!({"Int": 1}), "written back");
    let (_, moves) = s.until("moves", 3, |n| n["current"] == json!("busy")).await;
    assert_eq!(moves["previous"], "calm", "{moves}");
    let seeking = s.node("seeking").await;
    assert_eq!(seeking["seek_request"], json!(-1.0), "consumed: {seeking}");
    let stride = number(&s.node("stride").await["clip"]["time"]);
    assert!((stride - 0.4).abs() <= 1e-4, "seeked to 0.4 s: {stride}");
    let remaining = number(&moves["remaining"]);
    assert!(
        (remaining - (1.6 - stride)).abs() <= 2.0 / 60.0,
        "the stride's cycle has {remaining} s left at {stride} s"
    );

    // The additive shot: fired once, then replayed by its autorestart after 0.5 s plus a random
    // extra of at most 1 s.
    s.patch(json!({"triggers": ["wave"]})).await;
    s.step(1).await;
    let body = s.node("body").await;
    assert_eq!(
        (&body["active"], &body["fires"]),
        (&json!(true), &json!(1)),
        "{body}"
    );
    let (_, ended) = s.until("body", 120, |n| n["active"] == json!(false)).await;
    let wait = number(&ended["restart_in"]);
    assert!(
        (0.5..=1.5 + 1.0 / 60.0).contains(&wait),
        "restart in {wait} s"
    );
    let (ticks, replayed) = s.until("body", 100, |n| n["active"] == json!(true)).await;
    assert_eq!(replayed["fires"], 2, "{replayed}");
    // 13.2's countdown: each tick after the end subtracts 1/60 until at most 1e-4 s is left, and
    // the next tick replays.
    let counted = ((wait - 1e-4) * 60.0).ceil() as u32;
    assert_eq!(
        ticks,
        counted + 1,
        "replayed after {ticks} ticks, {wait} s announced"
    );

    // A fade-out request fades it from its weight; abort then cancels the pending restart.
    s.step(10).await;
    s.patch(json!({"triggers": ["ease"]})).await;
    s.step(1).await;
    let body = s.node("body").await;
    assert_eq!(
        (&body["fading_out"], &body["active"]),
        (&json!(true), &json!(true)),
        "{body}"
    );
    s.until("body", 20, |n| n["active"] == json!(false)).await;
    s.patch(json!({"triggers": ["stop"]})).await;
    s.step(1).await;
    let body = s.node("body").await;
    assert_eq!(
        (&body["active"], &body["restart_in"]),
        (&json!(false), &Value::Null),
        "{body}"
    );
    s.step(150).await;
    assert_eq!(s.node("body").await["fires"], 2, "no restart after abort");

    // Fired again, abort stops it at once.
    s.patch(json!({"triggers": ["wave"]})).await;
    s.step(1).await;
    assert_eq!(s.node("body").await["fires"], 3);
    s.patch(json!({"triggers": ["stop"]})).await;
    s.step(1).await;
    let body = s.node("body").await;
    assert_eq!(body["active"], false, "{body}");
    s.client.shutdown().await;
}
