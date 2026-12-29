//! Behavior graphs on the behavior-tree runtime (M4 4.12e, M10): a `.graph.ron` of kind Behavior
//! compiles to the same flat `ai.BehaviorTree` a `.bt.ron` holds.

use std::collections::BTreeMap;

use concordia_ai::{Abort, BbType, BbValue, CmpOp, NodeKind, Pace, TaskKind, compile_behavior};
use concordia_graph::{ExecLink, GraphKind, Input, Literal, Node, NodeLibrary};

mod support;
use support::{guard, id, text};

#[test]
fn bt_graph_kind_compiles_to_bt_runtime() {
    let tree = compile_behavior(&guard(), &NodeLibrary::core()).unwrap();
    assert_eq!(
        tree.keys,
        BTreeMap::from([
            ("mood".into(), BbType::Text),
            ("target".into(), BbType::Entity),
            ("target_position".into(), BbType::Vec3)
        ])
    );
    // Selector [Condition(target set, lower) → MoveTo, Sequence [Wait 2, SetBlackboard mood]].
    assert!(matches!(tree.nodes[0].kind, NodeKind::Selector));
    assert_eq!(
        tree.nodes[1].kind,
        NodeKind::Condition {
            key: "target".into(),
            op: CmpOp::IsSet,
            value: BbValue::None,
            abort: Abort::Lower
        }
    );
    assert_eq!(
        tree.nodes[2].kind,
        NodeKind::Task(TaskKind::MoveTo {
            key: "target_position".into(),
            follow: false,
            pace: Pace::Walk
        })
    );
    assert_eq!(
        tree.nodes[5].kind,
        NodeKind::Task(TaskKind::SetBlackboard {
            key: "mood".into(),
            value: BbValue::Text("bored".into())
        })
    );
    insta::assert_json_snapshot!("guard_tree", tree);
}

#[test]
fn only_behavior_graphs_with_behavior_nodes_compile() {
    let lib = NodeLibrary::core();
    let mut wrong_kind = guard();
    wrong_kind.kind = GraphKind::Event;
    assert!(compile_behavior(&wrong_kind, &lib).is_err());
    // A data node can't be a tree node.
    let mut g = guard();
    g.nodes.insert(id(8), Node::new("entity.self"));
    g.exec
        .push(ExecLink(id(5), "child2".into(), id(8), "in".into()));
    let errors = compile_behavior(&g, &lib).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|d| d.node_id.as_deref() == Some(id(8).as_str())),
        "{errors:?}"
    );
    // A value that doesn't parse for its key names the node and pin.
    let mut g = guard();
    g.nodes
        .get_mut(&id(3))
        .unwrap()
        .inputs
        .insert("op".into(), text("roughly"));
    let errors = compile_behavior(&g, &lib).unwrap_err();
    assert!(
        errors.iter().any(|d| d.pin.as_deref() == Some("op")),
        "{errors:?}"
    );
}

/// M23a 23a.1: following, timed turns and acts are written as nodes; left out, they default.
#[test]
fn new_task_settings_compile_from_a_graph() {
    let value = |v: Literal| Input::Value(v);
    let task = |node: Node| {
        let mut g = guard();
        g.nodes.insert(id(4), node);
        compile_behavior(&g, &NodeLibrary::core()).map(|tree| tree.nodes[2].kind.clone())
    };
    let act = |n: Node| n.with_input("action", text("wave"));
    assert_eq!(
        task(act(Node::new("behavior.act"))).unwrap(),
        NodeKind::Task(TaskKind::Act {
            action: "wave".into(),
            target_key: String::new(),
            limit_seconds: 10.0,
        })
    );
    let aimed = act(Node::new("behavior.act"))
        .with_input("target_key", text("target"))
        .with_input("limit_seconds", value(Literal::Float(2.0)));
    assert_eq!(
        task(aimed).unwrap(),
        NodeKind::Task(TaskKind::Act {
            action: "wave".into(),
            target_key: "target".into(),
            limit_seconds: 2.0,
        })
    );
    let find = Node::new("behavior.find_position")
        .with_input("query", text("ai/flank.query.ron"))
        .with_input("key", text("target_position"));
    assert_eq!(
        task(find).unwrap(),
        NodeKind::Task(TaskKind::FindPosition {
            query: "ai/flank.query.ron".into(),
            key: "target_position".into(),
        })
    );
    let turn = Node::new("behavior.face")
        .with_input("key", text("target"))
        .with_input("turn_speed", value(Literal::Float(90.0)));
    assert_eq!(
        task(turn).unwrap(),
        NodeKind::Task(TaskKind::FaceTarget {
            key: "target".into(),
            turn_speed: 90.0,
        })
    );
    let chase = Node::new("behavior.move_to")
        .with_input("key", text("target"))
        .with_input("follow", value(Literal::Bool(true)));
    assert_eq!(
        task(chase).unwrap(),
        NodeKind::Task(TaskKind::MoveTo {
            key: "target".into(),
            follow: true,
            pace: Pace::Walk
        })
    );
}

/// M23a 23a.3: a turn is a decorator; its cost defaults to 1.
#[test]
fn a_turn_compiles_from_a_graph() {
    let turn = |cost: Option<i64>| {
        let mut g = guard();
        let mut node = Node::new("behavior.take_turn")
            .with_input("pool", text("strike"))
            .with_input("key", text("target"));
        if let Some(cost) = cost {
            node = node.with_input("cost", Input::Value(Literal::Int(cost)));
        }
        g.nodes.insert(id(4), node);
        let wait = Node::new("behavior.wait");
        let wait = wait.with_input("seconds", Input::Value(Literal::Float(1.0)));
        g.nodes.insert(id(8), wait);
        let child = ExecLink(id(4), "child".into(), id(8), "in".into());
        g.exec.push(child);
        compile_behavior(&g, &NodeLibrary::core()).map(|tree| tree.nodes[2].kind.clone())
    };
    let expected = |cost| NodeKind::TakeTurn {
        pool: "strike".into(),
        key: "target".into(),
        cost,
    };
    assert_eq!(turn(None).unwrap(), expected(1));
    assert_eq!(turn(Some(2)).unwrap(), expected(2));
    assert!(turn(Some(0)).is_err(), "a turn costs something");
}

/// M23a 23a.3: places, calls and sharing are written as nodes.
#[test]
fn teamwork_compiles_from_a_graph() {
    let task = |node: Node| {
        let mut g = guard();
        g.nodes.insert(id(4), node);
        compile_behavior(&g, &NodeLibrary::core()).map(|tree| tree.nodes[2].kind.clone())
    };
    let call = Node::new("behavior.call").with_input("topic", text("help"));
    let expected = |about_key: &str| {
        NodeKind::Task(TaskKind::Call {
            topic: "help".into(),
            about_key: about_key.into(),
        })
    };
    assert_eq!(task(call.clone()).unwrap(), expected(""));
    let about = call.with_input("about_key", text("target"));
    assert_eq!(task(about).unwrap(), expected("target"));
    let share = Node::new("behavior.share")
        .with_input("key", text("target"))
        .with_input("group_key", text("enemy"));
    assert_eq!(
        task(share).unwrap(),
        NodeKind::Task(TaskKind::Share {
            key: "target".into(),
            group_key: "enemy".into(),
        })
    );
    let mut g = guard();
    let place = Node::new("behavior.take_place")
        .with_input("around", text("target"))
        .with_input("radius", Input::Value(Literal::Float(4.0)))
        .with_input("key", text("target_position"));
    g.nodes.insert(id(4), place);
    let walk = Node::new("behavior.move_to").with_input("key", text("target_position"));
    g.nodes.insert(id(8), walk);
    g.exec
        .push(ExecLink(id(4), "child".into(), id(8), "in".into()));
    let tree = compile_behavior(&g, &NodeLibrary::core()).unwrap();
    assert_eq!(
        tree.nodes[2].kind,
        NodeKind::TakePlace {
            around: "target".into(),
            radius: 4.0,
            key: "target_position".into(),
        }
    );
}

/// M23a 23a.4: every move is a node, and `run` sets `MoveTo`'s pace.
#[test]
fn moves_compile_from_a_graph() {
    let float = |v| Input::Value(Literal::Float(v));
    let node = |op: &str| Node::new(op).with_input("key", text("target"));
    let key = || "target".to_owned();
    let cases = [
        (
            node("behavior.strafe")
                .with_input("radius", float(5.0))
                .with_input("clockwise", Input::Value(Literal::Bool(true))),
            TaskKind::Strafe {
                key: key(),
                radius: 5.0,
                clockwise: true,
                seconds: 0.0,
            },
        ),
        (
            node("behavior.keep_distance")
                .with_input("min", float(3.0))
                .with_input("max", float(6.0)),
            TaskKind::KeepDistance {
                key: key(),
                min: 3.0,
                max: 6.0,
            },
        ),
        (Node::new("behavior.dodge"), TaskKind::Dodge),
        (
            node("behavior.flee").with_input("distance", float(9.0)),
            TaskKind::Flee {
                key: key(),
                distance: 9.0,
            },
        ),
        (
            Node::new("behavior.patrol").with_input("route_key", text("target")),
            TaskKind::Patrol { route_key: key() },
        ),
        (
            Node::new("behavior.wander").with_input("radius", float(4.0)),
            TaskKind::Wander {
                radius: 4.0,
                around_key: String::new(),
            },
        ),
        (
            node("behavior.investigate").with_input("seconds", float(2.0)),
            TaskKind::Investigate {
                key: key(),
                seconds: 2.0,
            },
        ),
        (
            node("behavior.stay_near").with_input("distance", float(4.0)),
            TaskKind::StayNear {
                key: key(),
                distance: 4.0,
            },
        ),
        (
            node("behavior.move_to").with_input("run", Input::Value(Literal::Bool(true))),
            TaskKind::MoveTo {
                key: key(),
                follow: false,
                pace: Pace::Run,
            },
        ),
    ];
    for (node, expected) in cases {
        let mut g = guard();
        g.nodes.insert(id(4), node);
        let tree = compile_behavior(&g, &NodeLibrary::core()).unwrap();
        assert_eq!(tree.nodes[2].kind, NodeKind::Task(expected));
    }
}
