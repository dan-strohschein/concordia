//! Behavior graphs to behavior trees (M4 4.12e, M10): a checked `.graph.ron` of kind Behavior
//! becomes the flat `ai.BehaviorTree` the runtime ticks. Graph variables are the blackboard keys;
//! node parameters are constant inputs; children follow the exec pins in order.

use std::collections::{BTreeMap, BTreeSet};

use concordia_graph::{
    Code, Diagnostic, Graph, GraphKind, Input, Literal, Node, NodeLibrary, check, pin_number,
};

use crate::utility::{self, Consideration, Curve, Selection, UtilityOption};
use crate::{
    Abort, BbType, BbValue, BehaviorTree, CmpOp, NodeKind, Pace, ParallelPolicy, Spec, TaskKind,
};

/// Checks and compiles a Behavior graph.
pub fn compile_behavior(graph: &Graph, lib: &NodeLibrary) -> Result<BehaviorTree, Vec<Diagnostic>> {
    let report = check(graph, lib);
    if !report.is_ok() {
        return Err(report.diagnostics);
    }
    if graph.kind != GraphKind::Behavior {
        return Err(vec![diag(
            None,
            None,
            "only Behavior graphs compile to behavior trees".into(),
        )]);
    }
    let keys = keys(graph)?;
    let root = graph
        .nodes
        .iter()
        .find(|(_, n)| n.op == "behavior.root")
        .map(|(id, _)| id.as_str());
    let Some(child) = root.and_then(|r| children(graph, r, &["child"]).into_iter().next()) else {
        return Err(vec![diag(
            root,
            Some("child"),
            "the root has no child".into(),
        )]);
    };
    let mut c = Compiler {
        graph,
        keys: &keys,
        visiting: BTreeSet::new(),
    };
    let spec = c.spec(child).map_err(|d| vec![d])?;
    BehaviorTree::build(keys, spec).map_err(|e| vec![diag(None, None, e.to_string())])
}

fn diag(node: Option<&str>, pin: Option<&str>, message: String) -> Diagnostic {
    Diagnostic {
        code: Code::unsupported_node,
        node_id: node.map(str::to_owned),
        pin: pin.map(str::to_owned),
        message,
        suggestion: None,
    }
}

/// The graph's variables as blackboard keys.
fn keys(graph: &Graph) -> Result<BTreeMap<String, BbType>, Vec<Diagnostic>> {
    let mut keys = BTreeMap::new();
    let mut errors = Vec::new();
    for v in &graph.variables {
        let ty = match v.ty.as_str() {
            "bool" => BbType::Bool,
            "i32" | "i64" => BbType::Int,
            "f32" => BbType::Float,
            "Vec3" => BbType::Vec3,
            "EntityId" => BbType::Entity,
            "String" => BbType::Text,
            other => {
                errors.push(diag(None, Some(&v.name), format!("variable `{}` is a {other}; blackboard keys are bool, i32, i64, f32, Vec3, EntityId or String", v.name)));
                continue;
            }
        };
        keys.insert(v.name.clone(), ty);
    }
    match errors.is_empty() {
        true => Ok(keys),
        false => Err(errors),
    }
}

/// The nodes linked from `node`'s exec outputs `pins`, in pin order.
fn children<'g>(graph: &'g Graph, node: &str, pins: &[&str]) -> Vec<&'g str> {
    pins.iter()
        .flat_map(|pin| {
            graph
                .exec
                .iter()
                .filter(move |e| e.0 == node && e.1 == *pin)
                .map(|e| e.2.as_str())
        })
        .collect()
}

/// The graph's tree nodes in the order they are tried, as [`compile_behavior`] numbers them. It
/// goes as far as it can in a graph with mistakes.
pub fn step_order(graph: &Graph) -> Vec<String> {
    let root = graph.nodes.iter().find(|(_, n)| n.op == "behavior.root");
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    let mut next: Vec<&str> = root.map(|(id, _)| id.as_str()).into_iter().collect();
    while let Some(id) = next.pop() {
        let Some(node) = graph.nodes.get(id).filter(|_| seen.insert(id)) else {
            continue;
        };
        if !["behavior.root", "behavior.option"].contains(&node.op.as_str()) {
            order.push(id.to_owned());
        }
        let below = numbered_children(graph, id).into_iter();
        let below: Vec<&str> = below.chain(children(graph, id, &["child"])).collect();
        next.extend(below.into_iter().rev());
    }
    order
}

/// The shape a `utility.` node with these constants has.
pub(crate) fn curve_of(op: &str, inputs: &BTreeMap<String, Literal>) -> Result<Curve, String> {
    let mut node = Node::new(op);
    let constants = inputs.iter();
    node.inputs = constants
        .map(|(pin, value)| (pin.clone(), Input::Value(value.clone())))
        .collect();
    let params = Params {
        id: "",
        node: &node,
        keys: &BTreeMap::new(),
    };
    params.curve().map_err(|d| d.message)
}

struct Compiler<'g> {
    graph: &'g Graph,
    keys: &'g BTreeMap<String, BbType>,
    visiting: BTreeSet<String>,
}

/// The nodes linked from `node`'s `child0`, `child1`, …, by number.
fn numbered_children<'g>(graph: &'g Graph, node: &str) -> Vec<&'g str> {
    let of_node = graph.exec.iter().filter(|e| e.0 == node);
    let mut found: Vec<(u32, &str)> = of_node
        .filter_map(|e| Some((pin_number(&e.1, "child")?, e.2.as_str())))
        .collect();
    found.sort_by_key(|(n, _)| *n);
    found.into_iter().map(|(_, child)| child).collect()
}

impl Compiler<'_> {
    /// Node `id` and all below it, with its name.
    fn spec(&mut self, id: &str) -> Result<Spec, Diagnostic> {
        let spec = self.nameless(id)?;
        let label = self.graph.labels.get(id);
        Ok(spec.named(label.map_or("", |l| &l.name)))
    }

    fn nameless(&mut self, id: &str) -> Result<Spec, Diagnostic> {
        if !self.visiting.insert(id.to_owned()) {
            return Err(diag(
                Some(id),
                None,
                "a behavior tree can't loop back on itself".into(),
            ));
        }
        let node = &self.graph.nodes[id];
        let p = Params {
            id,
            node,
            keys: self.keys,
        };
        if node.op == "behavior.utility" {
            let spec = self.utility(id, &p);
            self.visiting.remove(id);
            return spec;
        }
        let (kind, pins): (NodeKind, &[&str]) = match node.op.as_str() {
            "behavior.sequence" => (NodeKind::Sequence, &["child0"]),
            "behavior.selector" => (NodeKind::Selector, &["child0"]),
            "behavior.parallel" => (
                NodeKind::Parallel {
                    policy: p.policy()?,
                },
                &["child0"],
            ),
            "behavior.random" => (
                NodeKind::RandomSelector {
                    weights: Vec::new(),
                },
                &["child0"],
            ),
            "behavior.condition" => (p.condition()?, &["child"]),
            "behavior.cooldown" => (
                NodeKind::Cooldown {
                    seconds: p.float("seconds")?,
                },
                &["child"],
            ),
            "behavior.loop" => (
                NodeKind::Loop {
                    count: p.int("count").unwrap_or(0).max(0) as u32,
                },
                &["child"],
            ),
            "behavior.take_turn" => (
                NodeKind::TakeTurn {
                    pool: p.text("pool")?,
                    key: p.key("key")?.0,
                    cost: p.int("cost").unwrap_or(1).max(0) as u32,
                },
                &["child"],
            ),
            "behavior.take_place" => (
                NodeKind::TakePlace {
                    around: p.key("around")?.0,
                    radius: p.float("radius")?,
                    key: p.key("key")?.0,
                },
                &["child"],
            ),
            "behavior.time_limit" => (
                NodeKind::TimeLimit {
                    seconds: p.float("seconds")?,
                },
                &["child"],
            ),
            "behavior.inverter" => (NodeKind::Inverter, &["child"]),
            _ => (NodeKind::Task(p.task()?), &[]),
        };
        let mut children = Vec::new();
        let linked = match pins {
            ["child0"] => numbered_children(self.graph, id),
            _ => self::children(self.graph, id, pins),
        };
        for child in linked {
            children.push(self.spec(child)?);
        }
        self.visiting.remove(id);
        let kind = match kind {
            NodeKind::RandomSelector { .. } => NodeKind::RandomSelector {
                weights: p.weights(children.len())?,
            },
            other => other,
        };
        Ok(Spec::new(kind).children(children))
    }

    /// A `behavior.utility` and its `behavior.option`s.
    fn utility(&mut self, id: &str, p: &Params<'_>) -> Result<Spec, Diagnostic> {
        let momentum = p.opt_float("momentum")?.unwrap_or(0.0);
        let selection = match p.node.inputs.contains_key("top_n") {
            true => Selection::TopN {
                n: p.int("top_n")?.clamp(0, u32::MAX.into()) as u32,
                momentum,
            },
            false => Selection::Best { momentum },
        };
        let (mut options, mut branches) = (Vec::new(), Vec::new());
        for option in numbered_children(self.graph, id) {
            let node = &self.graph.nodes[option];
            let fail = |pin, message: &str| Err(diag(Some(option), pin, message.to_owned()));
            if node.op != "behavior.option" {
                return fail(
                    None,
                    "a `behavior.utility`'s children are `behavior.option`s",
                );
            }
            let branch = self::children(self.graph, option, &["child"]);
            let [branch] = branch.as_slice() else {
                return fail(Some("child"), "an option needs one child");
            };
            let of_option = Params {
                id: option,
                node,
                keys: self.keys,
            };
            options.push(of_option.option(self.graph)?);
            branches.push(self.spec(branch)?);
        }
        let kind = NodeKind::UtilitySelector { options, selection };
        Ok(Spec::new(kind).children(branches))
    }
}

/// A node's constant parameters.
struct Params<'a> {
    id: &'a str,
    node: &'a Node,
    keys: &'a BTreeMap<String, BbType>,
}

impl Params<'_> {
    fn fail<T>(&self, pin: &str, message: String) -> Result<T, Diagnostic> {
        Err(diag(Some(self.id), Some(pin), message))
    }

    fn literal(&self, pin: &str) -> Option<&Literal> {
        match self.node.inputs.get(pin) {
            Some(Input::Value(v)) => Some(v),
            _ => None,
        }
    }

    fn text(&self, pin: &str) -> Result<String, Diagnostic> {
        match self.literal(pin) {
            Some(Literal::Text(t)) => Ok(t.clone()),
            _ => self.fail(pin, format!("`{pin}` must be a constant text")),
        }
    }

    fn opt_text(&self, pin: &str) -> Option<String> {
        self.text(pin).ok()
    }

    fn float(&self, pin: &str) -> Result<f32, Diagnostic> {
        match self.literal(pin) {
            Some(Literal::Float(f)) => Ok(*f as f32),
            Some(Literal::Int(i)) => Ok(*i as f32),
            _ => self.fail(pin, format!("`{pin}` must be a constant number")),
        }
    }

    /// An optional number; one that is linked or of another type is an error.
    fn opt_float(&self, pin: &str) -> Result<Option<f32>, Diagnostic> {
        match self.node.inputs.contains_key(pin) {
            true => self.float(pin).map(Some),
            false => Ok(None),
        }
    }

    /// An optional yes or no (absent: no).
    fn opt_flag(&self, pin: &str) -> Result<bool, Diagnostic> {
        match (self.node.inputs.contains_key(pin), self.literal(pin)) {
            (false, _) => Ok(false),
            (true, Some(Literal::Bool(b))) => Ok(*b),
            _ => self.fail(pin, format!("`{pin}` must be a constant bool")),
        }
    }

    fn int(&self, pin: &str) -> Result<i64, Diagnostic> {
        match self.literal(pin) {
            Some(Literal::Int(i)) => Ok(*i),
            _ => self.fail(pin, format!("`{pin}` must be a constant integer")),
        }
    }

    /// A key the graph declares.
    fn key(&self, pin: &str) -> Result<(String, BbType), Diagnostic> {
        let key = self.text(pin)?;
        match self.keys.get(&key) {
            Some(ty) => Ok((key, *ty)),
            None => self.fail(
                pin,
                format!("`{key}` isn't a graph variable (the blackboard's keys are its variables)"),
            ),
        }
    }

    /// `text` as a value of `ty`.
    fn value(&self, pin: &str, text: &str, ty: BbType) -> Result<BbValue, Diagnostic> {
        let t = text.trim();
        let bad = || {
            diag(
                Some(self.id),
                Some(pin),
                format!("{t:?} isn't a {ty:?} value"),
            )
        };
        Ok(match ty {
            BbType::Bool => BbValue::Bool(t.parse().map_err(|_| bad())?),
            BbType::Int => BbValue::Int(t.parse().map_err(|_| bad())?),
            BbType::Float => BbValue::Float(t.parse().map_err(|_| bad())?),
            BbType::Text => BbValue::Text(text.to_owned()),
            BbType::Vec3 => {
                let v: Vec<f32> = t
                    .split(',')
                    .map(|x| x.trim().parse())
                    .collect::<Result<_, _>>()
                    .map_err(|_| bad())?;
                BbValue::Vec3(v.try_into().map_err(|_| bad())?)
            }
            BbType::Entity => BbValue::Entity(t.parse().map_err(|_| bad())?),
        })
    }

    /// A `behavior.option` without its child.
    fn option(&self, graph: &Graph) -> Result<UtilityOption, Diagnostic> {
        let factors = self.node.inputs.iter();
        let mut factors: Vec<(u32, &str, &Input)> = factors
            .filter_map(|(pin, input)| Some((pin_number(pin, "factor")?, pin.as_str(), input)))
            .collect();
        factors.sort_by_key(|(n, ..)| *n);
        let mut considerations = Vec::new();
        for (_, pin, input) in factors {
            let Input::Link(from, _) = input else {
                return self.fail(pin, "link a factor from a `utility.` curve".into());
            };
            let curve = Params {
                id: from,
                node: &graph.nodes[from],
                keys: self.keys,
            };
            considerations.push(curve.consideration()?);
        }
        Ok(UtilityOption {
            name: self.text("name")?,
            weight: self.opt_float("weight")?.unwrap_or(1.0),
            considerations,
        })
    }

    /// A curve node's shape; what it doesn't set has the engine's default.
    fn curve(&self) -> Result<Curve, Diagnostic> {
        let or = |pin: &str, default: f32| Ok(self.opt_float(pin)?.unwrap_or(default));
        Ok(match self.node.op.as_str() {
            "utility.linear" => Curve::Linear {
                slope: or("slope", 1.0)?,
                intercept: or("intercept", 0.0)?,
            },
            "utility.polynomial" => Curve::Polynomial {
                exponent: or("exponent", 2.0)?,
                slope: or("slope", 1.0)?,
                x_shift: or("x_shift", 0.0)?,
                y_shift: or("y_shift", 0.0)?,
            },
            "utility.logistic" => Curve::Logistic {
                steepness: or("steepness", 10.0)?,
                midpoint: or("midpoint", 0.5)?,
            },
            "utility.logit" => Curve::Logit {
                scale: or("scale", 0.1)?,
            },
            "utility.piecewise" => Curve::Piecewise {
                points: self.points()?,
            },
            other => {
                let message = format!(
                    "`{other}` is no factor: use utility.linear, polynomial, logistic, logit or piecewise"
                );
                return Err(diag(Some(self.id), None, message));
            }
        })
    }

    /// A curve node as a factor.
    fn consideration(&self) -> Result<Consideration, Diagnostic> {
        let curve = self.curve()?;
        let given = |pin: &&str| self.node.inputs.contains_key(*pin);
        let sources: Vec<&str> = ["key", "value", "graph"]
            .into_iter()
            .filter(given)
            .collect();
        let input = match sources.as_slice() {
            ["key"] => utility::Input::Key(self.key("key")?.0),
            ["value"] => utility::Input::Constant(self.float("value")?),
            ["graph"] => utility::Input::Graph(self.text("graph")?),
            _ => return self.fail("key", "give one of `key`, `value` and `graph`".into()),
        };
        Ok(Consideration { input, curve })
    }

    /// `points`, written `x y, x y`.
    fn points(&self) -> Result<Vec<[f32; 2]>, Diagnostic> {
        let text = self.text("points")?;
        let pairs = text.split(',').map(|pair| {
            let mut numbers = pair.split_whitespace().map(|n| n.parse::<f32>().ok());
            match (numbers.next(), numbers.next(), numbers.next()) {
                (Some(Some(x)), Some(Some(y)), None) => Some([x, y]),
                _ => None,
            }
        });
        match pairs.collect::<Option<Vec<_>>>() {
            Some(points) if points.is_sorted_by(|a, b| a[0] <= b[0]) => Ok(points),
            _ => self.fail(
                "points",
                format!("{text:?}: points like `0 0, 0.5 1`, from left to right"),
            ),
        }
    }

    fn policy(&self) -> Result<ParallelPolicy, Diagnostic> {
        match self.opt_text("policy").as_deref() {
            None | Some("all") => Ok(ParallelPolicy::All),
            Some("one") => Ok(ParallelPolicy::One),
            Some(other) => self.fail("policy", format!("{other:?}: use `all` or `one`")),
        }
    }

    fn weights(&self, n: usize) -> Result<Vec<f32>, Diagnostic> {
        let Some(text) = self.opt_text("weights") else {
            return Ok(vec![1.0; n]);
        };
        let w: Vec<f32> = text
            .split(',')
            .map(|x| x.trim().parse())
            .collect::<Result<_, _>>()
            .map_err(|_| {
                diag(
                    Some(self.id),
                    Some("weights"),
                    format!("{text:?}: numbers like `1, 2, 1`"),
                )
            })?;
        match w.len() == n {
            true => Ok(w),
            false => self.fail("weights", format!("{} weights for {n} children", w.len())),
        }
    }

    fn condition(&self) -> Result<NodeKind, Diagnostic> {
        let (key, ty) = self.key("key")?;
        let op = match self.opt_text("op").as_deref().unwrap_or("eq") {
            "eq" => CmpOp::Eq,
            "ne" => CmpOp::Ne,
            "lt" => CmpOp::Lt,
            "le" => CmpOp::Le,
            "gt" => CmpOp::Gt,
            "ge" => CmpOp::Ge,
            "set" => CmpOp::IsSet,
            "unset" => CmpOp::NotSet,
            other => {
                return self.fail(
                    "op",
                    format!("{other:?}: use eq, ne, lt, le, gt, ge, set or unset"),
                );
            }
        };
        let value = match (op, self.opt_text("value")) {
            (CmpOp::IsSet | CmpOp::NotSet, _) | (_, None) => BbValue::None,
            (_, Some(text)) => self.value("value", &text, ty)?,
        };
        let abort = match self.opt_text("abort").as_deref().unwrap_or("none") {
            "none" => Abort::None,
            "self" => Abort::SelfOnly,
            "lower" => Abort::Lower,
            other => return self.fail("abort", format!("{other:?}: use none, self or lower")),
        };
        Ok(NodeKind::Condition {
            key,
            op,
            value,
            abort,
        })
    }

    fn task(&self) -> Result<TaskKind, Diagnostic> {
        Ok(match self.node.op.as_str() {
            "behavior.move_to" => TaskKind::MoveTo {
                key: self.key("key")?.0,
                follow: self.opt_flag("follow")?,
                pace: match self.opt_flag("run")? {
                    true => Pace::Run,
                    false => Pace::Walk,
                },
            },
            "behavior.wait" => TaskKind::Wait {
                seconds: self.float("seconds")?,
            },
            "behavior.play_anim" => TaskKind::PlayAnim {
                trigger: self.text("trigger")?,
            },
            "behavior.face" => TaskKind::FaceTarget {
                key: self.key("key")?.0,
                turn_speed: self.opt_float("turn_speed")?.unwrap_or(0.0),
            },
            "behavior.find_position" => TaskKind::FindPosition {
                query: self.text("query")?,
                key: self.key("key")?.0,
            },
            "behavior.call" => TaskKind::Call {
                topic: self.text("topic")?,
                about_key: self.opt_text("about_key").unwrap_or_default(),
            },
            "behavior.share" => TaskKind::Share {
                key: self.key("key")?.0,
                group_key: self.text("group_key")?,
            },
            "behavior.strafe" => TaskKind::Strafe {
                key: self.key("key")?.0,
                radius: self.float("radius")?,
                clockwise: self.opt_flag("clockwise")?,
                seconds: self.opt_float("seconds")?.unwrap_or_default(),
            },
            "behavior.keep_distance" => TaskKind::KeepDistance {
                key: self.key("key")?.0,
                min: self.float("min")?,
                max: self.float("max")?,
            },
            "behavior.dodge" => TaskKind::Dodge,
            "behavior.flee" => TaskKind::Flee {
                key: self.key("key")?.0,
                distance: self.float("distance")?,
            },
            "behavior.patrol" => TaskKind::Patrol {
                route_key: self.opt_text("route_key").unwrap_or_default(),
            },
            "behavior.wander" => TaskKind::Wander {
                radius: self.float("radius")?,
                around_key: self.opt_text("around_key").unwrap_or_default(),
            },
            "behavior.investigate" => TaskKind::Investigate {
                key: self.key("key")?.0,
                seconds: self.float("seconds")?,
            },
            "behavior.stay_near" => TaskKind::StayNear {
                key: self.key("key")?.0,
                distance: self.float("distance")?,
            },
            "behavior.act" => TaskKind::Act {
                action: self.text("action")?,
                target_key: match self.opt_text("target_key").filter(|k| !k.is_empty()) {
                    Some(_) => self.key("target_key")?.0,
                    None => String::new(),
                },
                limit_seconds: self
                    .opt_float("limit_seconds")?
                    .unwrap_or_else(crate::bt::act_limit),
            },
            "behavior.use_action" => TaskKind::UseAction {
                target_key: self.key("target_key")?.0,
                approach: self.opt_float("approach")?.unwrap_or_default(),
                limit_seconds: self
                    .opt_float("limit_seconds")?
                    .unwrap_or_else(crate::bt::act_limit),
            },
            "behavior.set_key" => {
                let (key, ty) = self.key("key")?;
                let value = match self.node.inputs.contains_key("value") {
                    true => self.value("value", &self.text("value")?, ty)?,
                    false => BbValue::None,
                };
                TaskKind::SetBlackboard { key, value }
            }
            "behavior.cast" => TaskKind::CastSkill {
                skill: self.text("skill")?,
                target_key: self.key("target_key")?.0,
            },
            "behavior.run_graph" => TaskKind::RunGraph {
                graph: self.text("graph")?,
            },
            "behavior.plan" => TaskKind::Plan {
                goal: self.text("goal")?,
                deadline_ticks: self.int("deadline_ticks").unwrap_or(60).max(1) as u32,
                options: self
                    .text("options")?
                    .split(',')
                    .map(|o| o.trim().to_owned())
                    .filter(|o| !o.is_empty())
                    .collect(),
                key: self.key("key")?.0,
            },
            "behavior.succeed" => TaskKind::Succeed,
            "behavior.fail" => TaskKind::Fail,
            "behavior.custom" => TaskKind::Custom {
                name: self.text("name")?,
            },
            other => {
                return Err(diag(
                    Some(self.id),
                    None,
                    format!("`{other}` isn't a behavior-tree node"),
                ));
            }
        })
    }
}
