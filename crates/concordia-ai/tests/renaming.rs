//! Renaming what a brain remembers, everywhere it is used (M23b 23b.3, ADR-0304 E9).

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_ai::{
    AiModule, BbType, BehaviorTree, CmpOp, Consideration, Curve, Input, NodeKind, Selection, Spec,
    TaskKind, UtilityOption, behavior_to_graph,
};
use concordia_api::{ApiError, ApiErrorKind, Engine, EngineConfig};
use serde_json::{Value, json};

const GOAT: &str = "ai/goat.bt.ron";
const DOG: &str = "ai/dog.graph.ron";
const CAT: &str = "ai/cat.bt.ron";
const PROFILE: &str = "// Shy.\n\nProfile(\n    format: 1,\n    brain: \"ai/goat.bt.ron\",\n    settings: (\n        // The loudest \"scare\" first.\n        interests: { \"scare\": (notices: Sides([\"loud\"])) },\n        keys: { \"worry\": Float(1.0) },\n    ),\n    variants: { \"brave\": (interests: { \"scare\": (enabled: false) }) },\n)\n";
const QUERY: &str = "// Away from it.\nPositionQuery(\n    generator: Ring(around: Key(\"scare\"), radii: [8.0], count: 8),\n)\n";
const SCRIPT: &str =
    "fn scared(bb: &Blackboard) -> bool {\n    bb.has(\"scare\") // not \"scared\"\n}\n";

fn keys(extra: &[(&str, BbType)]) -> BTreeMap<String, BbType> {
    let all = [
        ("scare", BbType::Entity),
        ("scare_position", BbType::Vec3),
        ("place", BbType::Vec3),
        ("worry", BbType::Float),
    ];
    let all = all.iter().chain(extra);
    all.map(|(k, ty)| ((*k).to_owned(), *ty)).collect()
}

/// Uses `scare` in a condition and a query, its position in a walk, and `worry` in two scores.
fn tree(extra: &[(&str, BbType)]) -> BehaviorTree {
    let task = |t: TaskKind| Spec::new(NodeKind::Task(t));
    let find = task(TaskKind::FindPosition {
        query: "ai/away.query.ron".into(),
        key: "place".into(),
    });
    let walk = task(TaskKind::MoveTo {
        key: "scare_position".into(),
        follow: false,
        pace: Default::default(),
    });
    let set = NodeKind::Condition {
        key: "scare".into(),
        op: CmpOp::IsSet,
        value: concordia_ai::BbValue::None,
        abort: Default::default(),
    };
    let score = |input| Consideration {
        input,
        curve: Curve::Linear {
            slope: 1.0,
            intercept: 0.0,
        },
    };
    let option = |name: &str, input| UtilityOption {
        name: name.into(),
        weight: 1.0,
        considerations: vec![score(input)],
    };
    let choose = NodeKind::UtilitySelector {
        options: vec![
            // Named like the key, but no use of it.
            option("scare", Input::Key("worry".into())),
            option("walk", Input::Graph("ai/worry.graph.ron".into())),
        ],
        selection: Selection::Best { momentum: 0.0 },
    };
    let guarded = Spec::new(set).children(vec![find]);
    let root = Spec::new(choose).children(vec![guarded, walk]);
    BehaviorTree::build(keys(extra), root).unwrap()
}

struct Project {
    dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
}

impl Project {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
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
        p.write(GOAT, &concordia_scene::write_document(&tree(&[])).unwrap());
        p.write("ai/goat.profile.ron", PROFILE);
        p.write("ai/away.query.ron", QUERY);
        p.write("ai/worry.graph.ron", &worry_squared());
        p.write("scripts/goat/src/lib.rs", SCRIPT);
        p.write(".hidden/a.rs", SCRIPT);
        p.call("session.open", json!({"client": "t", "actor": "agent:t"}))
            .unwrap();
        p.call(
            "scene.new",
            json!({"path": "scenes/a.scene.ron", "name": "A"}),
        )
        .unwrap();
        p
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.dir.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(path)).unwrap()
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<Value, ApiError> {
        let ask = json!({"path": GOAT, "from": from, "to": to});
        self.call("ai.key_rename", ask)
    }

    fn graph(&self, path: &str, tree: &BehaviorTree) {
        let graph = behavior_to_graph(tree, path).unwrap();
        self.write(path, &concordia_graph::write_graph(&graph).unwrap());
    }

    /// Every behavior file as text.
    fn all(&self) -> Vec<String> {
        let dir = self.dir.path().join("ai");
        let mut paths: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
        paths.sort_by_key(std::fs::DirEntry::file_name);
        let read = |e: &std::fs::DirEntry| std::fs::read_to_string(e.path()).unwrap();
        paths.iter().map(read).collect()
    }
}

/// `worry` × `worry`.
fn worry_squared() -> String {
    let id = concordia_graph::named_id;
    let mut g = concordia_graph::new_graph(concordia_graph::GraphKind::Function, id("worry"));
    let pin = |name: &str| concordia_graph::PinDecl {
        name: name.into(),
        ty: "f32".into(),
    };
    g.signature.inputs = vec![pin("worry")];
    g.signature.outputs = vec![pin("score")];
    g.signature.pure = true;
    let link = |from: &str, pin: &str| concordia_graph::Input::Link(id(from), pin.into());
    let mut mul = concordia_graph::Node::new("math.mul");
    mul.inputs.insert("a".into(), link("in", "worry"));
    mul.inputs.insert("b".into(), link("in", "worry"));
    let mut out = concordia_graph::Node::new("graph.output");
    out.inputs.insert("score".into(), link("mul", "out"));
    g.nodes
        .insert(id("in"), concordia_graph::Node::new("graph.input"));
    g.nodes.insert(id("mul"), mul);
    g.nodes.insert(id("out"), out);
    concordia_graph::write_graph(&g).unwrap()
}

fn paths(result: &Value) -> Vec<&str> {
    let files = result["files"].as_array().unwrap();
    files.iter().map(|f| f.as_str().unwrap()).collect()
}

#[test]
fn renaming_a_key_updates_every_use() {
    let mut p = Project::new();
    let before = p.all();
    let done = p.rename("scare", "threat").unwrap();
    let changed = ["ai/away.query.ron", GOAT, "ai/goat.profile.ron"];
    assert_eq!(paths(&done)[0], GOAT);
    let mut all = paths(&done);
    all.sort_unstable();
    assert_eq!(all, changed);
    let both = json!([["scare", "threat"], ["scare_position", "threat_position"]]);
    assert_eq!(done["renamed"], both);

    // The brain does the same under the new names, and everything still fits together.
    let now: BehaviorTree = concordia_scene::read_document(&p.read(GOAT)).unwrap();
    let as_before = concordia_scene::write_document(&tree(&[])).unwrap();
    let swapped = as_before
        .replace("\"scare", "\"threat")
        .replace("name: \"threat\"", "name: \"scare\"");
    let swapped: BehaviorTree = concordia_scene::read_document(&swapped).unwrap();
    assert_eq!(now, swapped);
    let check = json!({"path": "ai/goat.profile.ron"});
    let problems = p.call("ai.profile_check", check).unwrap();
    assert_eq!(problems["problems"], json!([]));
    // Only the names changed: comments and layout stay, and so does a name in another place.
    let swapped = |text: &str| text.replace("\"scare\":", "\"threat\":");
    assert_eq!(p.read("ai/goat.profile.ron"), swapped(PROFILE));
    assert_eq!(
        p.read("ai/away.query.ron"),
        QUERY.replace("\"scare\"", "\"threat\"")
    );
    // The script is listed, not changed.
    let line = json!([{"path": "scripts/goat/src/lib.rs", "line": 2, "text": "bb.has(\"scare\") // not \"scared\""}]);
    assert_eq!(done["mentions"], line);
    assert_eq!(p.read("scripts/goat/src/lib.rs"), SCRIPT);

    // One undo step takes it all back, comments too.
    p.call("txn.undo", json!({"actor": "agent:t"})).unwrap();
    assert_eq!(p.all(), before);
}

#[test]
fn a_preview_changes_nothing() {
    let mut p = Project::new();
    let before = p.all();
    let ask = json!({"path": GOAT, "from": "scare", "to": "threat", "preview": true});
    let would = p.call("ai.key_rename", ask).unwrap();
    assert_eq!(p.all(), before);
    assert_eq!(p.rename("scare", "threat").unwrap(), would);
}

#[test]
fn a_brain_that_shares_a_scoring_graph_changes_too() {
    let mut p = Project::new();
    p.graph(DOG, &tree(&[]));
    let done = p.rename("worry", "fear").unwrap();
    let mut all = paths(&done);
    all.sort_unstable();
    let changed = [DOG, GOAT, "ai/goat.profile.ron", "ai/worry.graph.ron"];
    assert_eq!(all, changed);
    for brain in [DOG, GOAT] {
        let read = p.call("ai.brain_read", json!({"path": brain})).unwrap();
        assert_eq!(read["problems"], json!([]), "{brain}");
    }
    // Both load with the scoring graph, whose own link moved with its input.
    let graph = concordia_graph::read_graph(&p.read("ai/worry.graph.ron")).unwrap();
    let scorer = concordia_ai::Scorer::new(&graph, &concordia_graph::NodeLibrary::core());
    let renamed: BehaviorTree = concordia_scene::read_document(&p.read(GOAT)).unwrap();
    scorer.unwrap().fits(&renamed.keys).unwrap();
}

#[test]
fn a_brain_that_shares_nothing_is_left_alone() {
    let mut p = Project::new();
    let alone = Spec::new(NodeKind::Task(TaskKind::FaceTarget {
        key: "scare".into(),
        turn_speed: 0.0,
    }));
    let alone = BehaviorTree::build(keys(&[]), alone).unwrap();
    p.write(CAT, &concordia_scene::write_document(&alone).unwrap());
    let before = p.read(CAT);
    let done = p.rename("scare", "threat").unwrap();
    assert!(!paths(&done).contains(&CAT));
    assert_eq!(p.read(CAT), before);
}

#[test]
fn names_that_cannot_change_are_refused_and_nothing_is_written() {
    let mut p = Project::new();
    p.graph(DOG, &tree(&[("fear", BbType::Bool)]));
    let before = p.all();
    for (from, to, why) in [
        ("scare", "place", "already"),
        ("worry", "fear", "ai/dog.graph.ron has a key `fear` already"),
        ("scare_position", "threat", "ends in _position"),
        ("scare", "call", "the engine fills"),
        ("in_danger", "danger", "the engine fills"),
        ("group.target", "target", "belong to the group"),
        ("scare", "big scare", "letters"),
        ("scare", "", "letters"),
        ("scare", "scare", "already"),
        ("nobody", "somebody", "no key"),
    ] {
        let refused = p.rename(from, to).unwrap_err();
        assert_eq!(refused.kind, ApiErrorKind::InvalidParams, "{refused:?}");
        assert!(refused.message.contains(why), "{from} → {to}: {refused:?}");
    }
    assert_eq!(p.all(), before);
}

#[test]
fn renaming_the_position_renames_its_interest() {
    let mut p = Project::new();
    let done = p.rename("scare_position", "threat_position").unwrap();
    assert_eq!(done["renamed"][0], json!(["scare", "threat"]));
    assert!(p.read("ai/goat.profile.ron").contains("\"threat\""));
}
