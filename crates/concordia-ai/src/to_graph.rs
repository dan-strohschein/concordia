//! A behavior tree as a Behavior graph (M23a 23a.5): what `ai.convert` writes.

use std::collections::BTreeMap;

use concordia_graph::{
    ExecLink, Graph, GraphKind, Input, Label, Literal, Node, NodeLibrary, Variable, named_id,
    new_graph,
};

use crate::utility::{self, Consideration, Curve, Selection, UtilityOption};
use crate::{
    Abort, BbType, BbValue, BehaviorTree, BtNode, CmpOp, NodeKind, Pace, ParallelPolicy, TaskKind,
    compile_behavior,
};

/// `tree` as a graph that compiles back to exactly it. `name` seeds the node ids, so the same tree
/// and name give the same graph.
pub fn behavior_to_graph(tree: &BehaviorTree, name: &str) -> Result<Graph, String> {
    let mut w = Writer {
        tree,
        name,
        graph: new_graph(GraphKind::Behavior, named_id(name)),
        row: 0.0,
    };
    // A new graph may bring its own root.
    w.graph.nodes.clear();
    w.graph.exec.clear();
    w.graph.layout.clear();
    w.graph.variables = tree.keys.iter().map(|(k, ty)| variable(k, *ty)).collect();
    let root = w.add("root", Node::new("behavior.root"), 0);
    let first = w.branch(0, 1);
    w.link(&root, "child", &first);
    match compile_behavior(&w.graph, &NodeLibrary::core()) {
        Ok(back) if back == *tree => Ok(w.graph),
        Ok(back) => Err(
            match back.nodes.iter().zip(&tree.nodes).find(|(a, b)| a != b) {
                Some((_, node)) => format!("a graph can't hold {:?} exactly", node.kind),
                None => "a graph can't hold this tree exactly".to_owned(),
            },
        ),
        Err(d) => Err(crate::loading::lines(&d)),
    }
}

fn variable(name: &str, ty: BbType) -> Variable {
    let ty = match ty {
        BbType::Bool => "bool",
        BbType::Int => "i64",
        BbType::Float => "f32",
        BbType::Vec3 => "Vec3",
        BbType::Entity => "EntityId",
        BbType::Text => "String",
    };
    Variable {
        name: name.to_owned(),
        ty: ty.to_owned(),
        default: None,
    }
}

struct Writer<'t> {
    tree: &'t BehaviorTree,
    name: &'t str,
    graph: Graph,
    /// Where the next leaf goes, down the page.
    row: f32,
}

impl Writer<'_> {
    /// Adds a node `depth` columns in; its id.
    fn add(&mut self, what: &str, node: Node, depth: u32) -> String {
        let id = named_id(&format!("{}/{what}", self.name));
        self.graph.nodes.insert(id.clone(), node);
        let place = (depth as f32 * 300.0, self.row * 160.0);
        self.graph.layout.insert(id.clone(), place);
        id
    }

    fn link(&mut self, from: &str, pin: &str, to: &str) {
        let link = ExecLink(from.into(), pin.into(), to.into(), "in".into());
        self.graph.exec.push(link);
    }

    /// Writes tree node `i` and all below it; its id.
    fn branch(&mut self, i: u32, depth: u32) -> String {
        let tree = self.tree;
        let BtNode { kind, name, .. } = &tree.nodes[i as usize];
        let children: Vec<u32> = tree.children(i).collect();
        let id = self.add(&i.to_string(), node(kind), depth);
        if !name.is_empty() {
            let label = Label {
                name: name.clone(),
                ..Label::default()
            };
            self.graph.labels.insert(id.clone(), label);
        }
        if let NodeKind::UtilitySelector { options, .. } = kind {
            for (n, (option, child)) in options.iter().zip(children).enumerate() {
                let option = self.option(&format!("{i}/{n}"), option, depth + 1);
                self.link(&id, &format!("child{n}"), &option);
                let below = self.branch(child, depth + 2);
                self.link(&option, "child", &below);
            }
            return id;
        }
        let one = matches!(kind.arity(), (_, 1));
        for (n, child) in children.iter().enumerate() {
            let below = self.branch(*child, depth + 1);
            let pin = if one {
                "child".to_owned()
            } else {
                format!("child{n}")
            };
            self.link(&id, &pin, &below);
        }
        if children.is_empty() {
            self.row += 1.0;
        }
        id
    }

    /// Writes an option, its factors stacked above it.
    fn option(&mut self, what: &str, option: &UtilityOption, depth: u32) -> String {
        let mut node = Node::new("behavior.option")
            .with_input("name", text(&option.name))
            .with_input("weight", number(option.weight));
        for (n, c) in option.considerations.iter().enumerate() {
            let curve = self.add(&format!("{what}/{n}"), factor(c), depth);
            self.row += 1.0;
            let link = Input::Link(curve, "out".to_owned());
            node = node.with_input(&format!("factor{n}"), link);
        }
        self.add(what, node, depth)
    }
}

fn text(t: &str) -> Input {
    Input::Value(Literal::Text(t.to_owned()))
}

/// `v` as short as it can be written (`0.1`, not `0.10000000149011612`).
fn number(v: f32) -> Input {
    let short = v.to_string().parse().unwrap_or(f64::from(v));
    Input::Value(Literal::Float(short))
}

fn whole(v: u32) -> Input {
    Input::Value(Literal::Int(v.into()))
}

/// `op` with the inputs given (none: left out).
fn with<const N: usize>(op: &str, inputs: [(&str, Option<Input>); N]) -> Node {
    let given = inputs
        .into_iter()
        .filter_map(|(pin, v)| Some((pin.to_owned(), v?)));
    Node {
        op: op.to_owned(),
        inputs: given.collect::<BTreeMap<_, _>>(),
    }
}

/// A text that may be empty, or a flag that may be off: then left out.
fn some_text(t: &str) -> Option<Input> {
    (!t.is_empty()).then(|| text(t))
}

fn some_flag(on: bool) -> Option<Input> {
    on.then_some(Input::Value(Literal::Bool(true)))
}

fn list(numbers: &[f32]) -> String {
    let numbers: Vec<String> = numbers.iter().map(f32::to_string).collect();
    numbers.join(", ")
}

/// A key's value as text (none: unset).
fn value(v: &BbValue) -> Option<Input> {
    Some(text(&match v {
        BbValue::None => return None,
        BbValue::Bool(b) => b.to_string(),
        BbValue::Int(i) => i.to_string(),
        BbValue::Float(f) => f.to_string(),
        BbValue::Vec3(v) => list(v),
        BbValue::Entity(e) => e.to_string(),
        BbValue::Text(t) => t.clone(),
    }))
}

/// Everything but a tree node's children.
fn node(kind: &NodeKind) -> Node {
    match kind {
        NodeKind::Sequence => Node::new("behavior.sequence"),
        NodeKind::Selector => Node::new("behavior.selector"),
        NodeKind::Inverter => Node::new("behavior.inverter"),
        NodeKind::Parallel { policy } => {
            let policy = match policy {
                ParallelPolicy::All => "all",
                ParallelPolicy::One => "one",
            };
            with("behavior.parallel", [("policy", Some(text(policy)))])
        }
        NodeKind::UtilitySelector { selection, .. } => {
            let (n, momentum) = match selection {
                Selection::Best { momentum } => (None, *momentum),
                Selection::TopN { n, momentum } => (Some(whole(*n)), *momentum),
            };
            let momentum = Some(number(momentum));
            with("behavior.utility", [("top_n", n), ("momentum", momentum)])
        }
        NodeKind::RandomSelector { weights } => {
            let weights = Some(text(&list(weights)));
            with("behavior.random", [("weights", weights)])
        }
        NodeKind::Condition {
            key,
            op,
            value: v,
            abort,
        } => {
            let op = match op {
                CmpOp::Eq => "eq",
                CmpOp::Ne => "ne",
                CmpOp::Lt => "lt",
                CmpOp::Le => "le",
                CmpOp::Gt => "gt",
                CmpOp::Ge => "ge",
                CmpOp::IsSet => "set",
                CmpOp::NotSet => "unset",
            };
            let abort = match abort {
                Abort::None => "none",
                Abort::SelfOnly => "self",
                Abort::Lower => "lower",
            };
            let inputs = [
                ("key", Some(text(key))),
                ("op", Some(text(op))),
                ("value", value(v)),
                ("abort", Some(text(abort))),
            ];
            with("behavior.condition", inputs)
        }
        NodeKind::Cooldown { seconds } => {
            with("behavior.cooldown", [("seconds", Some(number(*seconds)))])
        }
        NodeKind::Loop { count } => with("behavior.loop", [("count", Some(whole(*count)))]),
        NodeKind::TimeLimit { seconds } => {
            with("behavior.time_limit", [("seconds", Some(number(*seconds)))])
        }
        NodeKind::TakeTurn { pool, key, cost } => {
            let inputs = [
                ("pool", Some(text(pool))),
                ("key", Some(text(key))),
                ("cost", Some(whole(*cost))),
            ];
            with("behavior.take_turn", inputs)
        }
        NodeKind::TakePlace {
            around,
            radius,
            key,
        } => {
            let inputs = [
                ("around", Some(text(around))),
                ("radius", Some(number(*radius))),
                ("key", Some(text(key))),
            ];
            with("behavior.take_place", inputs)
        }
        NodeKind::Task(kind) => task(kind),
    }
}

fn factor(c: &Consideration) -> Node {
    let source = match &c.input {
        utility::Input::Constant(v) => ("value", number(*v)),
        utility::Input::Key(k) => ("key", text(k)),
        utility::Input::Graph(path) => ("graph", text(path)),
    };
    let some = |v: f32| Some(number(v));
    let node = match &c.curve {
        Curve::Linear { slope, intercept } => with(
            "utility.linear",
            [("slope", some(*slope)), ("intercept", some(*intercept))],
        ),
        Curve::Polynomial {
            exponent,
            slope,
            x_shift,
            y_shift,
        } => with(
            "utility.polynomial",
            [
                ("exponent", some(*exponent)),
                ("slope", some(*slope)),
                ("x_shift", some(*x_shift)),
                ("y_shift", some(*y_shift)),
            ],
        ),
        Curve::Logistic {
            steepness,
            midpoint,
        } => with(
            "utility.logistic",
            [
                ("steepness", some(*steepness)),
                ("midpoint", some(*midpoint)),
            ],
        ),
        Curve::Logit { scale } => with("utility.logit", [("scale", some(*scale))]),
        Curve::Piecewise { points } => {
            let points: Vec<String> = points.iter().map(|[x, y]| format!("{x} {y}")).collect();
            let points = Some(text(&points.join(", ")));
            with("utility.piecewise", [("points", points)])
        }
    };
    node.with_input(source.0, source.1)
}

fn task(kind: &TaskKind) -> Node {
    let key = |k: &str| ("key", Some(text(k)));
    let metres = |pin: &'static str, v: f32| (pin, Some(number(v)));
    match kind {
        TaskKind::MoveTo {
            key: k,
            follow,
            pace,
        } => {
            let run = some_flag(*pace == Pace::Run);
            let inputs = [key(k), ("follow", some_flag(*follow)), ("run", run)];
            with("behavior.move_to", inputs)
        }
        TaskKind::Strafe {
            key: k,
            radius,
            clockwise,
            seconds,
        } => with(
            "behavior.strafe",
            [
                key(k),
                metres("radius", *radius),
                ("clockwise", some_flag(*clockwise)),
                metres("seconds", *seconds),
            ],
        ),
        TaskKind::KeepDistance { key: k, min, max } => with(
            "behavior.keep_distance",
            [key(k), metres("min", *min), metres("max", *max)],
        ),
        TaskKind::Dodge => Node::new("behavior.dodge"),
        TaskKind::Flee { key: k, distance } => {
            with("behavior.flee", [key(k), metres("distance", *distance)])
        }
        TaskKind::Patrol { route_key } => {
            with("behavior.patrol", [("route_key", some_text(route_key))])
        }
        TaskKind::Wander { radius, around_key } => with(
            "behavior.wander",
            [
                metres("radius", *radius),
                ("around_key", some_text(around_key)),
            ],
        ),
        TaskKind::Investigate { key: k, seconds } => with(
            "behavior.investigate",
            [key(k), metres("seconds", *seconds)],
        ),
        TaskKind::StayNear { key: k, distance } => with(
            "behavior.stay_near",
            [key(k), metres("distance", *distance)],
        ),
        TaskKind::Wait { seconds } => with("behavior.wait", [metres("seconds", *seconds)]),
        TaskKind::PlayAnim { trigger } => {
            with("behavior.play_anim", [("trigger", Some(text(trigger)))])
        }
        TaskKind::FaceTarget { key: k, turn_speed } => {
            with("behavior.face", [key(k), metres("turn_speed", *turn_speed)])
        }
        TaskKind::SetBlackboard { key: k, value: v } => {
            with("behavior.set_key", [key(k), ("value", value(v))])
        }
        TaskKind::CastSkill { skill, target_key } => {
            let inputs = [
                ("skill", Some(text(skill))),
                ("target_key", Some(text(target_key))),
            ];
            with("behavior.cast", inputs)
        }
        TaskKind::FindPosition { query, key: k } => with(
            "behavior.find_position",
            [("query", Some(text(query))), key(k)],
        ),
        TaskKind::Act {
            action,
            target_key,
            limit_seconds,
        } => with(
            "behavior.act",
            [
                ("action", Some(text(action))),
                ("target_key", some_text(target_key)),
                metres("limit_seconds", *limit_seconds),
            ],
        ),
        TaskKind::UseAction {
            target_key,
            approach,
            limit_seconds,
        } => with(
            "behavior.use_action",
            [
                ("target_key", Some(text(target_key))),
                metres("approach", *approach),
                metres("limit_seconds", *limit_seconds),
            ],
        ),
        TaskKind::Call { topic, about_key } => {
            let inputs = [
                ("topic", Some(text(topic))),
                ("about_key", some_text(about_key)),
            ];
            with("behavior.call", inputs)
        }
        TaskKind::Share { key: k, group_key } => with(
            "behavior.share",
            [key(k), ("group_key", Some(text(group_key)))],
        ),
        TaskKind::RunGraph { graph } => with("behavior.run_graph", [("graph", Some(text(graph)))]),
        TaskKind::Plan {
            goal,
            deadline_ticks,
            options,
            key: k,
        } => with(
            "behavior.plan",
            [
                ("goal", Some(text(goal))),
                ("deadline_ticks", Some(whole(*deadline_ticks))),
                ("options", Some(text(&options.join(", ")))),
                key(k),
            ],
        ),
        TaskKind::Succeed => Node::new("behavior.succeed"),
        TaskKind::Fail => Node::new("behavior.fail"),
        TaskKind::Custom { name } => with("behavior.custom", [("name", Some(text(name)))]),
    }
}
