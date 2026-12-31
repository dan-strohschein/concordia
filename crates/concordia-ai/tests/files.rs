//! Reading and editing profiles and position queries through the API (M23b 23b.3).

use std::path::Path;
use std::sync::Arc;

use concordia_ai::AiModule;
use concordia_api::{ApiError, ApiErrorKind, Engine, EngineConfig};
use serde_json::{Value, json};

const PROFILE: &str = "ai/goat.profile.ron";
const QUERY: &str = "ai/away.query.ron";
const PROFILE_TEXT: &str = "// Shy.\nProfile(\n    format: 1,\n    brain: \"ai/goat.bt.ron\",\n    settings: (\n        // Never in a hurry.\n        moves: (walk: 1.5, run: 4.0),\n        keys: { \"worry\": Float(1.0) },\n    ),\n    variants: { \"brave\": (keys: { \"worry\": Float(0.0) }) },\n)\n";
const QUERY_TEXT: &str = "// Away from it.\nPositionQuery(\n    generator: Ring(around: Key(\"scare\"), radii: [8.0], count: 8),\n    // Close by.\n    scores: [(measure: PathLength, range: (20.0, 0.0))],\n)\n";
const BRAIN_TEXT: &str = "BehaviorTree(\n    keys: { \"worry\": Float },\n    nodes: [(kind: Task(Act(action: \"butt\", target_key: \"\")), end: 1)],\n)\n";

struct Project {
    dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
}

impl Project {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ai")).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.journal.sync = false;
        config.modules = vec![Arc::new(AiModule::default())];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut p = Self {
            dir,
            engine,
            session,
        };
        for (path, text) in [
            (PROFILE, PROFILE_TEXT),
            (QUERY, QUERY_TEXT),
            ("ai/goat.bt.ron", BRAIN_TEXT),
        ] {
            std::fs::write(p.file(path), text).unwrap();
        }
        let hello = json!({"client": "t", "actor": "agent:t"});
        p.call("session.open", hello).unwrap();
        let scene = json!({"path": "scenes/a.scene.ron", "name": "A"});
        p.call("scene.new", scene).unwrap();
        p
    }

    fn file(&self, path: &str) -> std::path::PathBuf {
        self.dir.path().join(Path::new(path))
    }

    fn text(&self, path: &str) -> String {
        std::fs::read_to_string(self.file(path)).unwrap()
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn edit(&mut self, path: &str, changes: Value) -> Result<Value, ApiError> {
        self.call("ai.file_edit", json!({"path": path, "changes": changes}))
    }
}

#[test]
fn a_profile_reads_with_its_defaults_and_what_its_brain_offers() {
    let mut p = Project::new();
    let read = p.call("ai.profile_read", json!({"path": PROFILE})).unwrap();
    let settings = &read["profile"]["settings"];
    assert_eq!(settings["moves"], json!({"walk": 1.5, "run": 4.0}));
    assert_eq!(settings.get("senses"), None, "only what the file sets");
    let brain = &read["brains"]["ai/goat.bt.ron"];
    assert_eq!(
        *brain,
        json!({"keys": {"worry": "Float"}, "actions": ["butt"]})
    );
    assert_eq!(read["problems"], json!([]));
    // Every setting a layer may name has a default to show.
    for (group, fields) in [
        ("moves", "walk run turn face_travel can_dodge reaction"),
        (
            "senses",
            "sight_range sight_fov hearing_range memory_seconds eye_height notices",
        ),
        ("interest", "notices pick enabled"),
        ("give_up", "after_seconds beyond_home rest_seconds"),
        ("calls", "range answers delay pass_on join"),
        ("pool", "limit order hold_seconds"),
        ("action", "min_range max_range weight cooldown turn enabled"),
    ] {
        for field in fields.split(' ') {
            let found = read["defaults"][group].get(field);
            assert!(found.is_some(), "{group}.{field}: {}", read["defaults"]);
        }
    }
    assert!(!read["defaults"]["lost_sight"].is_null());
}

#[test]
fn editing_a_profile_keeps_the_rest_of_its_text() {
    let mut p = Project::new();
    let changes = json!([
        {"at": "/settings/moves/walk", "value": 2.0},
        {"at": "/settings/moves/run", "value": null},
        {"at": "/variants/brave/senses/sight_range", "value": 30.0},
    ]);
    let done = p.edit(PROFILE, changes).unwrap();
    assert_eq!(done, json!({"changed": true, "problems": []}));
    let expected = PROFILE_TEXT
        .replace("(walk: 1.5, run: 4.0)", "(walk: 2.0)")
        .replace(
            "Float(0.0) })",
            "Float(0.0) }, senses: (sight_range: 30.0))",
        );
    assert_eq!(p.text(PROFILE), expected);
    p.call("txn.undo", json!({"actor": "agent:t"})).unwrap();
    assert_eq!(p.text(PROFILE), PROFILE_TEXT);
}

#[test]
fn a_whole_variant_comes_and_goes() {
    let mut p = Project::new();
    let add = json!([{"at": "/variants/calm", "value": {"moves": {"run": 1.0}}}]);
    p.edit(PROFILE, add).unwrap();
    assert!(p.text(PROFILE).contains("\"calm\": (moves: (run: 1.0))"));
    p.edit(PROFILE, json!([{"at": "/variants/calm"}])).unwrap();
    assert_eq!(p.text(PROFILE), PROFILE_TEXT);
}

#[test]
fn an_edit_that_says_the_same_writes_nothing() {
    let mut p = Project::new();
    let same =
        json!([{"at": "/settings/moves/walk", "value": 1.5}, {"at": "/settings/calls/range"}]);
    assert_eq!(p.edit(PROFILE, same).unwrap()["changed"], json!(false));
    assert_eq!(p.text(PROFILE), PROFILE_TEXT);
}

#[test]
fn what_the_brain_does_not_know_is_a_problem_not_a_refusal() {
    let mut p = Project::new();
    let change = json!([{"at": "/settings/keys/wory", "value": {"Float": 1.0}}]);
    let done = p.edit(PROFILE, change).unwrap();
    assert_eq!(done["problems"][0]["at"], "settings.keys.wory");
}

#[test]
fn a_wrong_change_is_refused_and_nothing_is_written() {
    let mut p = Project::new();
    for (path, at, value) in [
        (PROFILE, "/settings/moves/walk", json!("fast")),
        (PROFILE, "/settings/moves/walk", json!(-1.0)),
        (PROFILE, "/settings/moves/wlak", json!(1.0)),
        (PROFILE, "/brain", Value::Null),
        (PROFILE, "/format", json!(2)),
        (PROFILE, "/brain/x", json!(1)),
        (PROFILE, "settings", json!({})),
        (QUERY, "/scores/4", json!({})),
        (QUERY, "/scores/0/range", json!([1.0, 1.0])),
        ("ai/goat.bt.ron", "/keys/x", json!("Float")),
    ] {
        // The good change before it isn't written either.
        let good = match path {
            QUERY => json!({"at": "/on_navmesh", "value": false}),
            _ => json!({"at": "/settings/side", "value": "goats"}),
        };
        let refused = p.edit(path, json!([good, {"at": at, "value": value}]));
        let refused = refused.expect_err(at);
        assert_eq!(
            refused.kind,
            ApiErrorKind::InvalidParams,
            "{at}: {refused:?}"
        );
    }
    assert_eq!(p.text(PROFILE), PROFILE_TEXT);
    assert_eq!(p.text(QUERY), QUERY_TEXT);
}

#[test]
fn a_profile_with_a_senseless_number_can_be_put_right() {
    let mut p = Project::new();
    let broken = PROFILE_TEXT.replace("walk: 1.5", "walk: -1.5");
    std::fs::write(p.file(PROFILE), &broken).unwrap();
    let read = p.call("ai.profile_read", json!({"path": PROFILE})).unwrap();
    assert_eq!(read["problems"][0]["at"], "settings.moves.walk");
    // Another setting may change first.
    let run = json!([{"at": "/settings/moves/run", "value": 5.0}]);
    p.edit(PROFILE, run).unwrap();
    let walk = json!([{"at": "/settings/moves/walk", "value": 1.0}]);
    assert_eq!(p.edit(PROFILE, walk).unwrap()["problems"], json!([]));
}

#[test]
fn editing_a_query_keeps_the_rest_of_its_text() {
    let mut p = Project::new();
    let read = p.call("ai.query_read", json!({"path": QUERY})).unwrap();
    assert_eq!(read["problem"], Value::Null);
    assert_eq!(read["query"]["on_navmesh"], json!(true), "defaults too");
    let changes = json!([
        {"at": "/generator/Ring/count", "value": 12},
        {"at": "/filters/-", "value": "Reachable"},
        {"at": "/scores/0/range/0", "value": 25.0},
    ]);
    p.edit(QUERY, changes).unwrap();
    let expected = QUERY_TEXT
        .replace("count: 8", "count: 12")
        .replace("(20.0, 0.0)", "(25.0, 0.0)")
        .replace("))],\n)", "))],\n    filters: [Reachable],\n)");
    assert_eq!(p.text(QUERY), expected);
}

#[test]
fn one_item_of_a_list_can_be_taken_out() {
    let mut p = Project::new();
    let seen = json!({"SeenBy": {"from": {"Key": "scare"}}});
    let add = json!([
        {"at": "/filters/-", "value": "Reachable"},
        {"at": "/filters/-", "value": seen},
    ]);
    p.edit(QUERY, add).unwrap();
    p.edit(QUERY, json!([{"at": "/filters/0"}])).unwrap();
    let read = p.call("ai.query_read", json!({"path": QUERY})).unwrap();
    let left = read["query"]["filters"].as_array().unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0]["SeenBy"]["from"], seen["SeenBy"]["from"]);
    assert!(p.text(QUERY).contains("// Close by."), "{}", p.text(QUERY));
}

#[test]
fn a_score_curve_samples_as_scoring_does() {
    let mut p = Project::new();
    let at = json!([0.0, 0.25, 1.0]);
    let node = json!({"op": "utility.linear", "inputs": {"slope": {"Float": 0.5}}});
    let read = p.call("ai.curve_sample", json!({"node": node, "at": at}));
    let read = read.unwrap();
    assert_eq!(read["values"], json!([0.0, 0.125, 0.5]));
    // The node's own default for what it leaves out.
    assert_eq!(read["curve"]["Linear"]["intercept"], json!(0.0));
    let curve = json!({"Piecewise": {"points": [[0.0, 1.0], [0.5, 0.0]]}});
    let read = p.call("ai.curve_sample", json!({"curve": curve, "at": at}));
    assert_eq!(read.unwrap()["values"], json!([1.0, 0.5, 0.0]));
    for wrong in [
        json!({"at": at}),
        json!({"at": at, "curve": curve, "node": node}),
        json!({"at": at, "node": {"op": "math.add"}}),
        json!({"at": at, "node": {"op": "utility.piecewise", "inputs": {"points": {"Text": "a"}}}}),
        json!({"at": vec![0.0; 5000], "curve": curve}),
    ] {
        let refused = p.call("ai.curve_sample", wrong).unwrap_err();
        assert_eq!(refused.kind, ApiErrorKind::InvalidParams);
    }
}
