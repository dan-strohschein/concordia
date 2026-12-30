//! Everything a brain does as a graph (M23a 23a.5): any number of children, utility selectors,
//! scores from Function graphs, and turning a `.bt.ron` into a graph.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_ai::{
    Abort, AiModule, BbType, BbValue, BehaviorTree, Blackboard, CmpOp, Consideration, Curve,
    Input as Source, NodeKind, Pace, ParallelPolicy, Scorer, Selection, Spec, TaskKind,
    UtilityOption, behavior_to_graph, compile_behavior,
};
use concordia_api::{Engine, EngineConfig};
use concordia_core::id::{EntityId, SessionId};
use concordia_graph::{
    ExecLink, Graph, GraphKind, Input, Literal, Node, NodeLibrary, PinDecl, new_graph,
};
use serde_json::{Value, json};

mod support;
use support::{guard, id, text};

fn task(kind: TaskKind) -> Spec {
    Spec::new(NodeKind::Task(kind))
}

fn wait(seconds: f32) -> Spec {
    task(TaskKind::Wait { seconds })
}

fn key(name: &str) -> String {
    name.to_owned()
}

fn keys() -> BTreeMap<String, BbType> {
    let keys = [
        ("foe", BbType::Entity),
        ("spot", BbType::Vec3),
        ("health", BbType::Float),
        ("friends", BbType::Int),
        ("alarmed", BbType::Bool),
        ("mood", BbType::Text),
        ("group.enemy", BbType::Entity),
    ];
    keys.map(|(k, ty)| (k.to_owned(), ty)).into()
}

fn option(name: &str, weight: f32, factors: Vec<(Source, Curve)>) -> UtilityOption {
    let factors = factors.into_iter();
    UtilityOption {
        name: name.to_owned(),
        weight,
        considerations: factors
            .map(|(input, curve)| Consideration { input, curve })
            .collect(),
    }
}

fn line() -> Curve {
    Curve::Linear {
        slope: 1.0,
        intercept: 0.0,
    }
}

/// Every task, with settings that aren't the defaults where there are any.
fn tasks() -> Vec<TaskKind> {
    let set = |k: &str, value| TaskKind::SetBlackboard { key: key(k), value };
    let foe: EntityId = "018bcfe5-6800-7008-b3d2-c59bf0da5cf6".parse().unwrap();
    vec![
        TaskKind::MoveTo {
            key: key("foe"),
            follow: true,
            pace: Pace::Run,
        },
        TaskKind::MoveTo {
            key: key("spot"),
            follow: false,
            pace: Pace::Walk,
        },
        TaskKind::Strafe {
            key: key("foe"),
            radius: 5.1,
            clockwise: true,
            seconds: 2.5,
        },
        TaskKind::KeepDistance {
            key: key("foe"),
            min: 0.1,
            max: 6.7,
        },
        TaskKind::Dodge,
        TaskKind::Flee {
            key: key("foe"),
            distance: 12.3,
        },
        TaskKind::Patrol {
            route_key: key("foe"),
        },
        TaskKind::Patrol {
            route_key: String::new(),
        },
        TaskKind::Wander {
            radius: 4.2,
            around_key: key("spot"),
        },
        TaskKind::Wander {
            radius: 4.2,
            around_key: String::new(),
        },
        TaskKind::Investigate {
            key: key("spot"),
            seconds: 3.3,
        },
        TaskKind::StayNear {
            key: key("foe"),
            distance: 3.7,
        },
        TaskKind::Wait { seconds: 1.0 / 3.0 },
        TaskKind::PlayAnim {
            trigger: key("wave"),
        },
        TaskKind::FaceTarget {
            key: key("foe"),
            turn_speed: 123.4,
        },
        set("alarmed", BbValue::Bool(true)),
        set("friends", BbValue::Int(-3)),
        set("health", BbValue::Float(0.1)),
        set("spot", BbValue::Vec3([0.1, -2.0, 1e-7])),
        set("mood", BbValue::Text(" bored, very ".into())),
        set("foe", BbValue::Entity(foe)),
        set("foe", BbValue::None),
        TaskKind::CastSkill {
            skill: key("frost"),
            target_key: key("foe"),
        },
        TaskKind::FindPosition {
            query: key("ai/flank.query.ron"),
            key: key("spot"),
        },
        TaskKind::Act {
            action: key("bow"),
            target_key: key("foe"),
            limit_seconds: 0.0,
        },
        TaskKind::Act {
            action: key("bow"),
            target_key: String::new(),
            limit_seconds: 7.7,
        },
        TaskKind::UseAction {
            target_key: key("foe"),
            approach: 6.5,
            limit_seconds: 7.7,
        },
        TaskKind::Call {
            topic: key("help"),
            about_key: key("foe"),
        },
        TaskKind::Share {
            key: key("foe"),
            group_key: key("enemy"),
        },
        TaskKind::RunGraph {
            graph: key("doors"),
        },
        TaskKind::Plan {
            goal: key("Cheer them up, please"),
            deadline_ticks: 90,
            options: vec![key("sing"), key("dance")],
            key: key("mood"),
        },
        TaskKind::Succeed,
        TaskKind::Fail,
        TaskKind::Custom { name: key("mine") },
    ]
}

/// A tree with every kind of node.
fn everything() -> BehaviorTree {
    let one = |kind| Spec::new(kind).children(vec![wait(0.7)]);
    let when = |k: &str, op, value, abort| {
        let key = key(k);
        one(NodeKind::Condition {
            key,
            op,
            value,
            abort,
        })
    };
    let conditions = vec![
        when("foe", CmpOp::IsSet, BbValue::None, Abort::Lower),
        when("foe", CmpOp::NotSet, BbValue::None, Abort::None),
        when(
            "mood",
            CmpOp::Ne,
            BbValue::Text("calm".into()),
            Abort::SelfOnly,
        ),
        when("alarmed", CmpOp::Eq, BbValue::Bool(false), Abort::None),
        when("health", CmpOp::Lt, BbValue::Float(0.3), Abort::None),
        when("health", CmpOp::Le, BbValue::Float(0.3), Abort::None),
        when("friends", CmpOp::Gt, BbValue::Int(2), Abort::None),
        when("friends", CmpOp::Ge, BbValue::Int(2), Abort::None),
    ];
    let decorators = vec![
        one(NodeKind::Cooldown { seconds: 3.1 }),
        one(NodeKind::Loop { count: 4 }),
        one(NodeKind::TimeLimit { seconds: 9.9 }),
        one(NodeKind::TakeTurn {
            pool: key("strike"),
            key: key("foe"),
            cost: 2,
        }),
        one(NodeKind::TakePlace {
            around: key("foe"),
            radius: 3.3,
            key: key("spot"),
        }),
        one(NodeKind::Inverter),
    ];
    let polynomial = Curve::Polynomial {
        exponent: 2.2,
        slope: -1.0,
        x_shift: 0.1,
        y_shift: 1.0,
    };
    let points = vec![[0.0, 0.1], [0.5, 1.0], [1.0, 0.3]];
    let options = vec![
        option(
            "fight",
            1.3,
            vec![
                (Source::Key(key("health")), polynomial),
                (
                    Source::Key(key("friends")),
                    Curve::Logistic {
                        steepness: 9.0,
                        midpoint: 0.4,
                    },
                ),
                (Source::Constant(0.9), Curve::Logit { scale: 0.2 }),
            ],
        ),
        option(
            "talk",
            1.0,
            vec![(Source::Graph(key("ai/calm.graph.ron")), line())],
        ),
        option("rest", 0.2, Vec::new()),
        option(
            "sing",
            0.4,
            vec![(Source::Constant(0.5), Curve::Piecewise { points })],
        ),
        option("dance", 0.4, vec![(Source::Key(key("alarmed")), line())]),
    ];
    let utility = |selection| {
        let branches = (0..options.len()).map(|n| wait(n as f32)).collect();
        let options = options.clone();
        Spec::new(NodeKind::UtilitySelector { options, selection }).children(branches)
    };
    let root = Spec::new(NodeKind::Selector).children(vec![
        Spec::new(NodeKind::Sequence).children(tasks().into_iter().map(task).collect()),
        Spec::new(NodeKind::Parallel {
            policy: ParallelPolicy::One,
        })
        .children(conditions),
        Spec::new(NodeKind::Parallel {
            policy: ParallelPolicy::All,
        })
        .children(decorators),
        Spec::new(NodeKind::RandomSelector {
            weights: vec![0.1, 2.0],
        })
        .children(vec![wait(1.0), wait(2.0)]),
        utility(Selection::Best { momentum: 0.15 }),
        utility(Selection::TopN {
            n: 3,
            momentum: 0.0,
        }),
    ]);
    BehaviorTree::build(keys(), root).unwrap()
}

#[test]
fn every_node_kind_round_trips_through_a_graph() {
    let tree = everything();
    let lib = NodeLibrary::core();
    let graph = behavior_to_graph(&tree, "ai/all.graph.ron").unwrap();
    let written = concordia_graph::write_graph(&graph).unwrap();
    let read = concordia_graph::read_graph(&written).unwrap();
    assert_eq!(compile_behavior(&read, &lib).unwrap(), tree);
    // Whoever adds a behavior node adds it to `everything`, and so to the converter.
    let used: BTreeSet<&str> = graph.nodes.values().map(|n| n.op.as_str()).collect();
    let missing: Vec<&str> = lib
        .ops()
        .filter(|op| op.starts_with("behavior.") && !used.contains(op))
        .collect();
    assert_eq!(missing, [] as [&str; 0]);
    let again = behavior_to_graph(&tree, "ai/all.graph.ron").unwrap();
    assert_eq!(again, graph, "the same ids each time");
    let places: BTreeSet<String> = graph.layout.values().map(|p| format!("{p:?}")).collect();
    assert_eq!(places.len(), graph.nodes.len(), "no node lies on another");
}

#[test]
fn a_tree_a_graph_cannot_hold_is_refused() {
    // Options of a plan are separated by commas in a graph.
    let plan = TaskKind::Plan {
        goal: key("choose"),
        deadline_ticks: 60,
        options: vec![key("stay, for now"), key("go")],
        key: key("mood"),
    };
    let tree = BehaviorTree::build(keys(), task(plan)).unwrap();
    let why = behavior_to_graph(&tree, "a").unwrap_err();
    assert!(why.contains("stay, for now"), "{why}");
}

fn waiting(seconds: f64) -> Node {
    Node::new("behavior.wait").with_input("seconds", Input::Value(Literal::Float(seconds)))
}

/// A sequence whose waits sit on the child pins given.
fn sequence(pins: &[&str]) -> Graph {
    let mut g = new_graph(GraphKind::Behavior, id(0));
    g.nodes.clear();
    g.exec.clear();
    g.nodes.insert(id(1), Node::new("behavior.root"));
    g.nodes.insert(id(2), Node::new("behavior.sequence"));
    g.exec
        .push(ExecLink(id(1), "child".into(), id(2), "in".into()));
    for (n, pin) in pins.iter().enumerate() {
        let node = id(10 + n as u32);
        g.nodes.insert(node.clone(), waiting(n as f64));
        g.exec
            .push(ExecLink(id(2), (*pin).into(), node, "in".into()));
    }
    g
}

#[test]
fn a_node_takes_any_number_of_children_in_number_order() {
    let lib = NodeLibrary::core();
    let pins = ["child10", "child2", "child9", "child0", "child4", "child11"];
    let tree = compile_behavior(&sequence(&pins), &lib).unwrap();
    let order: Vec<f32> = tree.nodes[1..]
        .iter()
        .map(|n| match n.kind {
            NodeKind::Task(TaskKind::Wait { seconds }) => seconds,
            _ => panic!("{n:?}"),
        })
        .collect();
    assert_eq!(order, [3.0, 1.0, 4.0, 2.0, 0.0, 5.0]);
    for wrong in [
        "child",
        "child01",
        "child-1",
        "child+1",
        "children4",
        "Child4",
    ] {
        assert!(
            compile_behavior(&sequence(&["child0", wrong]), &lib).is_err(),
            "{wrong}"
        );
    }
    let mut g = guard();
    for n in 0..4 {
        g.exec
            .push(ExecLink(id(3), format!("child{n}"), id(4), "in".into()));
    }
    assert!(
        compile_behavior(&g, &lib).is_err(),
        "a condition has one child"
    );
}

/// A utility graph with one option; `change` may spoil it.
fn utility(change: impl FnOnce(&mut Graph)) -> Result<BehaviorTree, String> {
    let mut g = sequence(&[]);
    let float = |v| Input::Value(Literal::Float(v));
    g.variables = keys()
        .keys()
        .filter(|k| *k == "health")
        .map(|k| concordia_graph::Variable {
            name: k.clone(),
            ty: "f32".into(),
            default: None,
        })
        .collect();
    g.nodes.insert(id(2), Node::new("behavior.utility"));
    let curve = Node::new("utility.logistic").with_input("key", text("health"));
    g.nodes.insert(id(3), curve);
    let option = Node::new("behavior.option")
        .with_input("name", text("fight"))
        .with_input("weight", float(2.0))
        .with_input("factor7", Input::Link(id(3), "out".into()));
    g.nodes.insert(id(4), option);
    g.nodes.insert(id(5), waiting(1.0));
    g.exec
        .push(ExecLink(id(2), "child0".into(), id(4), "in".into()));
    g.exec
        .push(ExecLink(id(4), "child".into(), id(5), "in".into()));
    change(&mut g);
    compile_behavior(&g, &NodeLibrary::core()).map_err(|d| format!("{d:?}"))
}

#[test]
fn a_utility_selector_is_written_in_nodes() {
    let tree = utility(|_| {}).unwrap();
    let logistic = Curve::Logistic {
        steepness: 10.0,
        midpoint: 0.5,
    };
    let expected = NodeKind::UtilitySelector {
        options: vec![option(
            "fight",
            2.0,
            vec![(Source::Key(key("health")), logistic)],
        )],
        selection: Selection::Best { momentum: 0.0 },
    };
    assert_eq!((&tree.nodes[0].kind, tree.nodes.len()), (&expected, 2));

    let refused = |says: &str, change: &dyn Fn(&mut Graph)| {
        let why = utility(|g| change(g)).unwrap_err();
        assert!(why.contains(says), "{why}");
    };
    let curve = |g: &mut Graph, node: Node| {
        g.nodes.insert(id(3), node);
    };
    let float = |v| Input::Value(Literal::Float(v));
    refused("one of `key`", &|g| curve(g, Node::new("utility.linear")));
    refused("one of `key`", &|g| {
        let both = Node::new("utility.linear").with_input("key", text("health"));
        curve(g, both.with_input("value", float(1.0)));
    });
    refused("is no factor", &|g| {
        curve(g, Node::new("utility.curve").with_input("x", float(1.0)));
    });
    for points in ["1 0, 0 1", "0 0 0", "0", "a b", ""] {
        refused("points", &|g| {
            let node = Node::new("utility.piecewise").with_input("value", float(1.0));
            curve(g, node.with_input("points", text(points)));
        });
    }
    refused("are `behavior.option`s", &|g| {
        g.exec
            .push(ExecLink(id(2), "child1".into(), id(5), "in".into()));
    });
    refused("needs one child", &|g| {
        g.exec.retain(|l| l.0 != id(4));
    });
    refused("link a factor", &|g| {
        let node = g.nodes.get_mut(&id(4)).unwrap();
        node.inputs.insert("factor8".into(), float(0.5));
    });
    // An option belongs to a utility selector.
    refused("isn't a behavior-tree node", &|g| {
        g.nodes.insert(id(2), Node::new("behavior.sequence"));
    });
}

/// f(health, friends) = (1 − health) × friends.
fn worry() -> Graph {
    let mut g = new_graph(GraphKind::Function, id(0));
    g.nodes.clear();
    let pin = |name: &str, ty: &str| PinDecl {
        name: name.into(),
        ty: ty.into(),
    };
    g.signature.inputs = vec![pin("health", "f32"), pin("friends", "f32")];
    g.signature.outputs = vec![pin("score", "f32")];
    g.signature.pure = true;
    let from = |n: u32, pin: &str| Input::Link(id(n), pin.into());
    let one = Input::Value(Literal::Float(1.0));
    let mut add = |n: u32, node: Node| g.nodes.insert(id(n), node);
    add(1, Node::new("graph.input"));
    let less = Node::new("math.sub").with_input("a", one);
    add(2, less.with_input("b", from(1, "health")));
    let times = Node::new("math.mul").with_input("a", from(2, "out"));
    add(3, times.with_input("b", from(1, "friends")));
    add(
        4,
        Node::new("graph.output").with_input("score", from(3, "out")),
    );
    g
}

#[test]
fn a_scoring_graph_reads_the_blackboard() {
    let lib = NodeLibrary::core();
    let scorer = Scorer::new(&worry(), &lib).unwrap();
    assert_eq!(scorer.fits(&keys()), Ok(()));
    let tree = BehaviorTree::build(keys(), wait(1.0)).unwrap();
    let mut bb = Blackboard::for_tree(&tree);
    assert_eq!(scorer.score(&bb), 0.0, "unset keys are 0");
    bb.set("health", BbValue::Float(0.25)).unwrap();
    bb.set("friends", BbValue::Int(2)).unwrap();
    assert_eq!(scorer.score(&bb), 1.5);
    bb.set("health", BbValue::Float(f32::NEG_INFINITY)).unwrap();
    assert_eq!(scorer.score(&bb), 0.0, "no number is 0");

    let with = |k: &str, ty| {
        let mut keys = keys();
        match ty {
            Some(ty) => keys.insert(key(k), ty),
            None => keys.remove(k),
        };
        scorer.fits(&keys).unwrap_err()
    };
    assert!(with("health", Some(BbType::Text)).contains("Text"));
    assert!(with("friends", None).contains("no key"));
    let refused = |change: &dyn Fn(&mut Graph)| {
        let mut g = worry();
        change(&mut g);
        Scorer::new(&g, &lib).unwrap_err()
    };
    assert!(refused(&|g| g.signature.inputs[0].ty = "EntityId".into()).contains("EntityId"));
    assert!(refused(&|g| g.signature.outputs[0].ty = "bool".into()).contains("one f32"));
    refused(&|g| g.signature.pure = false);
}

struct Project {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Project {
    fn new(files: &[(&str, String)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ai")).unwrap();
        for (path, text) in files {
            std::fs::write(dir.path().join(path), text).unwrap();
        }
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(7);
        config.journal.sync = false;
        config.modules = vec![Arc::new(AiModule::default())];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut p = Self {
            dir,
            engine,
            session,
        };
        p.ok(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        p.ok(
            "scene.new",
            json!({"path": "scenes/a.scene.ron", "name": "A"}),
        );
        p
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let result = self.engine.call(self.session, method, params);
        result.map_err(|e| e.message)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params)
            .unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    /// Spawns a brain with these values, and returns its decisions over 60 ticks.
    fn decisions(&mut self, tree: &str, values: Value) -> Value {
        let types = json!({"health": "Float", "friends": "Int"});
        let spawned = self.ok(
            "entity.spawn",
            json!({"components": {"ai.Brain": {"tree": tree},
                "ai.Blackboard": {"keys": types, "values": values, "version": 0}}}),
        );
        let trace = self.ok("ai.trace", json!({"entity": spawned["id"], "ticks": 60}));
        trace["ticks"].clone()
    }
}

/// Flees by `worry`, or fights by a constant 0.5.
fn torn() -> BehaviorTree {
    let options = vec![
        option("fight", 1.0, vec![(Source::Constant(0.5), line())]),
        option(
            "flee",
            1.0,
            vec![(Source::Graph(key("ai/worry.graph.ron")), line())],
        ),
    ];
    let selection = Selection::Best { momentum: 0.0 };
    let choose = Spec::new(NodeKind::UtilitySelector { options, selection })
        .children(vec![wait(0.2), wait(0.3)]);
    let root = Spec::new(NodeKind::Loop { count: 0 }).children(vec![choose]);
    let keys = [("health", BbType::Float), ("friends", BbType::Int)];
    BehaviorTree::build(keys.map(|(k, ty)| (key(k), ty)).into(), root).unwrap()
}

fn first_choice(ticks: &Value) -> u64 {
    let all = ticks.as_array().unwrap().iter();
    let mut decisions = all.flat_map(|t| t["decisions"].as_array().unwrap());
    decisions.find(|d| d["reason"] == "utility").unwrap()["choice"]
        .as_u64()
        .unwrap()
}

#[test]
fn a_function_graph_scores_an_option() {
    let tree = concordia_scene::write_document(&torn()).unwrap();
    let score = concordia_graph::write_graph(&worry()).unwrap();
    for (health, choice) in [(0.9, 0), (0.1, 1)] {
        let files = [
            ("ai/torn.bt.ron", tree.clone()),
            ("ai/worry.graph.ron", score.clone()),
        ];
        let mut p = Project::new(&files);
        let values = json!({"health": {"Float": health}, "friends": {"Int": 1}});
        let ticks = p.decisions("ai/torn.bt.ron", values);
        assert_eq!(first_choice(&ticks), choice, "health {health}");
    }
    // Without its scoring graph the brain doesn't run, rather than score 0.
    let mut p = Project::new(&[("ai/torn.bt.ron", tree)]);
    let ticks = p.decisions("ai/torn.bt.ron", json!({}));
    let idle = |t: &Value| t["decisions"].as_array().unwrap().is_empty();
    assert!(ticks.as_array().unwrap().iter().all(idle));
}

#[test]
fn a_converted_tree_decides_the_same() {
    let tree = concordia_scene::write_document(&torn()).unwrap();
    let score = concordia_graph::write_graph(&worry()).unwrap();
    let files = [("ai/torn.bt.ron", tree), ("ai/worry.graph.ron", score)];
    let values = json!({"health": {"Float": 0.2}, "friends": {"Int": 1}});
    let before = Project::new(&files).decisions("ai/torn.bt.ron", values.clone());

    let mut p = Project::new(&files);
    let made = p.ok("ai.convert", json!({"path": "ai/torn.bt.ron"}));
    assert_eq!(made, json!({"path": "ai/torn.graph.ron", "nodes": 4}));
    assert_eq!(p.decisions("ai/torn.graph.ron", values), before);

    let again = p.call("ai.convert", json!({"path": "ai/torn.bt.ron"}));
    assert!(again.unwrap_err().contains("already exists"));
    p.ok(
        "ai.convert",
        json!({"path": "ai/torn.bt.ron", "to": "ai/other.graph.ron"}),
    );
    assert!(p.dir.path().join("ai/other.graph.ron").exists());
    assert!(
        p.dir.path().join("ai/torn.bt.ron").exists(),
        "the original stays"
    );
    assert!(
        p.call("ai.convert", json!({"path": "ai/worry.graph.ron"}))
            .is_err()
    );
    assert!(
        p.call("ai.convert", json!({"path": "ai/none.bt.ron"}))
            .is_err()
    );
    let outside = json!({"path": "ai/torn.bt.ron", "to": "../torn.graph.ron"});
    assert!(p.call("ai.convert", outside).is_err());
}
