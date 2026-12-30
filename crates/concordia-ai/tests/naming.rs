//! Names for steps and reading a brain as a tree (M23b 23b.1, ADR-0304).

mod walkers;

use std::path::PathBuf;
use std::sync::Arc;

use concordia_ai::{
    AiModule, BehaviorTree, Consideration, Curve, History, Input, NodeKind, Selection, Spec,
    TaskKind, UtilityOption, behavior_to_graph, compile_behavior, step_order,
};
use concordia_api::{Engine, EngineConfig};
use concordia_graph::{Graph, GraphKind, Label, NodeLibrary, write_graph};
use serde_json::{Value, json};
use walkers::{build, rig, wait};

fn room(brain: &str) -> PathBuf {
    let ai = "../../examples/m23-test-room/ai";
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(ai)
        .join(brain)
}

const BRAINS: [&str; 5] = [
    "skirmisher.bt.ron",
    "shooter.bt.ron",
    "caller.bt.ron",
    "protector.bt.ron",
    "grazer.bt.ron",
];

/// The test room's brains, and one with a utility selector.
fn trees() -> Vec<BehaviorTree> {
    let read = |name| {
        let text = std::fs::read_to_string(room(name)).unwrap();
        concordia_scene::read_document(&text).unwrap()
    };
    let option = |name: &str| UtilityOption {
        name: name.into(),
        weight: 1.0,
        considerations: vec![Consideration {
            input: Input::Constant(0.5),
            curve: Curve::Linear {
                slope: 1.0,
                intercept: 0.0,
            },
        }],
    };
    let choose = NodeKind::UtilitySelector {
        options: vec![option("rest"), option("stretch")],
        selection: Selection::Best { momentum: 0.0 },
    };
    let stretch = Spec::new(NodeKind::Sequence).children(vec![wait(), wait()]);
    let root = Spec::new(choose).children(vec![wait(), stretch]);
    let mut trees: Vec<BehaviorTree> = BRAINS.into_iter().map(read).collect();
    trees.push(BehaviorTree::build([].into(), root).unwrap());
    trees
}

/// `graph` with every step named after its own node id.
fn named_after_ids(mut graph: Graph) -> Graph {
    let label = |id: &String| Label {
        name: id.clone(),
        note: "why".into(),
    };
    graph.labels = graph
        .nodes
        .keys()
        .map(|id| (id.clone(), label(id)))
        .collect();
    graph
}

#[test]
fn steps_are_listed_in_the_order_the_engine_numbers_them() {
    for tree in trees() {
        let graph = named_after_ids(behavior_to_graph(&tree, "a").unwrap());
        let compiled = compile_behavior(&graph, &NodeLibrary::core()).unwrap();
        let names: Vec<String> = compiled.nodes.iter().map(|n| n.name.clone()).collect();
        assert_eq!(step_order(&graph), names);
    }
}

#[test]
fn a_graph_with_mistakes_still_lists_its_steps() {
    let tree = trees().remove(4);
    let mut graph = behavior_to_graph(&tree, "a").unwrap();
    let whole = step_order(&graph);
    // A link back to the start, and a step of an unknown kind.
    let back = concordia_graph::ExecLink(
        whole.last().unwrap().clone(),
        "child".into(),
        whole[0].clone(),
        "in".into(),
    );
    graph.exec.push(back);
    graph.nodes.get_mut(&whole[2]).unwrap().op = "behavior.dance".into();
    assert_eq!(step_order(&graph), whole);
    assert_eq!(
        step_order(&concordia_graph::new_graph(
            GraphKind::Behavior,
            concordia_graph::named_id("b")
        )),
        Vec::<String>::new()
    );
}

#[test]
fn names_survive_text_and_conversion_and_change_nothing_else() {
    let plain = trees().remove(4);
    let text = concordia_scene::write_document(&plain).unwrap();
    assert!(!text.contains("name"), "an old file keeps its bytes");
    let mut named = plain.clone();
    named.nodes[0].name = "The goat's day".into();
    let text = concordia_scene::write_document(&named).unwrap();
    let back: BehaviorTree = concordia_scene::read_document(&text).unwrap();
    assert_eq!(back, named);
    let graph = behavior_to_graph(&named, "a").unwrap();
    assert_eq!(graph.labels.len(), 1);
    let mut compiled = compile_behavior(&graph, &NodeLibrary::core()).unwrap();
    assert_eq!(compiled.nodes[0].name, "The goat's day");
    compiled.nodes[0].name.clear();
    assert_eq!(compiled, plain);
}

#[test]
fn history_says_a_steps_name() {
    let rest = Spec::new(NodeKind::Task(TaskKind::Wait { seconds: 9.0 })).named("Rest");
    let mut r = rig(build(rest), 1);
    let me = r.actor(0.0, 0.0, None);
    r.step(3);
    let history = r.world.resource::<History>().unwrap();
    let first = history.since(me, 0).next().unwrap();
    assert_eq!((first.kind.as_str(), first.name.as_str()), ("Wait", "Rest"));
}

struct Project {
    dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
}

impl Project {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ai")).unwrap();
        std::fs::copy(room("grazer.bt.ron"), dir.path().join("ai/goat.bt.ron")).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(7);
        config.modules = vec![Arc::new(AiModule::default())];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        Self {
            dir,
            engine,
            session,
        }
    }

    fn read(&mut self, path: &str) -> Result<Value, concordia_api::ApiError> {
        let params = json!({"path": path});
        self.engine.call(self.session, "ai.brain_read", params)
    }

    fn write(&self, path: &str, graph: &Graph) {
        std::fs::write(self.dir.path().join(path), write_graph(graph).unwrap()).unwrap();
    }
}

#[test]
fn both_kinds_of_brain_read_as_the_same_tree() {
    let mut p = Project::new();
    let text = p.read("ai/goat.bt.ron").unwrap();
    assert_eq!(text["editable"], false);
    assert_eq!(text["problems"], json!([]));
    let steps = text["order"].as_array().unwrap();
    assert_eq!(steps.len(), trees()[4].nodes.len());
    assert!(
        !p.dir.path().join("ai/goat.graph.ron").exists(),
        "reading writes nothing"
    );

    let tree = &trees()[4];
    let graph = behavior_to_graph(tree, "ai/goat.bt.ron").unwrap();
    p.write("ai/goat.graph.ron", &graph);
    let read = p.read("ai/goat.graph.ron").unwrap();
    assert_eq!(read["editable"], true);
    assert_eq!(
        (&read["graph"], &read["order"]),
        (&text["graph"], &text["order"])
    );
}

#[test]
fn a_broken_brain_is_read_with_its_problems() {
    let mut p = Project::new();
    let mut graph = behavior_to_graph(&trees()[4], "a").unwrap();
    let steps = step_order(&graph);
    let wander = steps
        .iter()
        .find(|id| graph.nodes[*id].op == "behavior.wander");
    let wander = wander.unwrap().clone();
    graph
        .nodes
        .get_mut(&wander)
        .unwrap()
        .inputs
        .remove("radius");
    p.write("ai/goat.graph.ron", &graph);
    let read = p.read("ai/goat.graph.ron").unwrap();
    assert_eq!(read["order"].as_array().unwrap().len(), steps.len());
    assert_eq!(read["problems"][0]["node_id"], wander.as_str());

    graph.kind = GraphKind::Event;
    p.write("ai/other.graph.ron", &graph);
    assert!(p.read("ai/other.graph.ron").is_err(), "not a brain");
    assert!(p.read("ai/none.bt.ron").is_err());
    assert!(p.read("../goat.bt.ron").is_err());
}

/// The editor's unit tests draw these: the room's brains as `ai.brain_read` gives them, without the
/// saved positions. To write them again: `CONCORDIA_BLESS=1 cargo nextest run -p concordia-ai the_editors_brains`.
#[test]
fn the_editors_brains_are_fresh() {
    let dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../editor/ui/tests/fixtures/brains");
    for (name, tree) in BRAINS.iter().zip(trees()) {
        let graph = behavior_to_graph(&tree, name).unwrap();
        let mut read = json!({"order": step_order(&graph), "graph": graph.normalized()});
        read["graph"].as_object_mut().unwrap().remove("layout");
        let text = serde_json::to_string(&read).unwrap() + "\n";
        let file = dir.join(name.replace(".bt.ron", ".json"));
        if std::env::var_os("CONCORDIA_BLESS").is_some() {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&file, &text).unwrap();
        }
        let saved = std::fs::read_to_string(&file).unwrap_or_default();
        assert!(saved == text, "{name}: write the editor's copy again");
    }
}
