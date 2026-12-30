//! The node library (M4 4.9, D6, H4): a built-in core, `#[graph_node]` functions, and nodes
//! generated from the engine's registry (component get/set, signal raise/on).

use std::collections::BTreeMap;

use concordia_reflect::{GraphFnInfo, Shape, TypeRegistration, TypeRegistry, is_signal};
use serde::Serialize;

use crate::types::{GenericKind, PinType};

/// A typed data pin of a node.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PinDef {
    /// Name.
    pub name: String,
    /// Type.
    pub ty: PinType,
    /// Must be linked or given a value.
    pub required: bool,
}

/// A node the library offers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NodeDef {
    /// Stable operation id (what `.graph.ron` names).
    pub op: String,
    /// Library category.
    pub category: String,
    /// What it does.
    pub docs: String,
    /// No side effects and no control flow (callable from pure graphs).
    pub pure: bool,
    /// An entry point (an event: control starts here).
    pub event: bool,
    /// Its pins depend on the graph (`graph.input`, `graph.output`).
    pub dynamic: bool,
    /// Exec inputs.
    pub exec_in: Vec<String>,
    /// Exec outputs.
    pub exec_out: Vec<String>,
    /// Data inputs.
    pub inputs: Vec<PinDef>,
    /// Data outputs.
    pub outputs: Vec<PinDef>,
    /// It takes any number of exec outputs of this name and a number (`child0`, `child1`, …);
    /// `exec_out` lists the first few.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more_exec_out: Option<String>,
    /// It takes any number of inputs like this one, its name and a number (`factor0`, …).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more_inputs: Option<PinDef>,
}

impl NodeDef {
    /// Data input `name`.
    pub fn input(&self, name: &str) -> Option<&PinDef> {
        self.inputs.iter().find(|p| p.name == name)
    }

    /// Data output `name`.
    pub fn output(&self, name: &str) -> Option<&PinDef> {
        self.outputs.iter().find(|p| p.name == name)
    }
}

/// Every node a graph can use, by op.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeLibrary {
    nodes: BTreeMap<String, NodeDef>,
}

impl NodeLibrary {
    /// The built-in core and the `#[graph_node]` functions.
    pub fn core() -> Self {
        let mut lib = Self::default();
        for def in core_nodes() {
            lib.add(def);
        }
        for info in crate::fns::graph_fns() {
            lib.add(from_fn(&info));
        }
        lib
    }

    /// The core plus nodes for every registration `is_component` accepts: `raise.`/`on.` for
    /// signals, `get.`/`set.` (and field getters) for other components.
    pub fn build(
        registry: &TypeRegistry,
        is_component: impl Fn(&TypeRegistration) -> bool,
    ) -> Self {
        let mut lib = Self::core();
        for name in registry.names() {
            let Some(r) = registry.get_by_name(name) else {
                continue;
            };
            if !is_component(r) {
                continue;
            }
            let defs = match is_signal(r) {
                true => signal_nodes(r),
                false => component_nodes(r),
            };
            for def in defs {
                lib.add(def);
            }
        }
        lib
    }

    /// Adds (or replaces) a node.
    pub fn add(&mut self, def: NodeDef) {
        self.nodes.insert(def.op.clone(), def);
    }

    /// The node `op`.
    pub fn get(&self, op: &str) -> Option<&NodeDef> {
        self.nodes.get(op)
    }

    /// Every op, sorted.
    pub fn ops(&self) -> impl Iterator<Item = &str> {
        self.nodes.keys().map(String::as_str)
    }

    /// Every node, sorted by op.
    pub fn nodes(&self) -> impl Iterator<Item = &NodeDef> {
        self.nodes.values()
    }

    /// The library as JSON (what `graph.list_nodes` returns).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(&self.nodes).unwrap_or_default()
    }
}

fn pin(name: &str, ty: PinType, required: bool) -> PinDef {
    PinDef {
        name: name.to_owned(),
        ty,
        required,
    }
}

pub(crate) fn req(name: &str, ty: PinType) -> PinDef {
    pin(name, ty, true)
}

pub(crate) fn out(name: &str, ty: PinType) -> PinDef {
    pin(name, ty, false)
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// A pure data node.
pub(crate) fn pure(
    op: &str,
    category: &str,
    docs: &str,
    inputs: Vec<PinDef>,
    outputs: Vec<PinDef>,
) -> NodeDef {
    NodeDef {
        op: op.to_owned(),
        category: category.to_owned(),
        docs: docs.to_owned(),
        pure: true,
        event: false,
        dynamic: false,
        exec_in: Vec::new(),
        exec_out: Vec::new(),
        inputs,
        outputs,
        more_exec_out: None,
        more_inputs: None,
    }
}

/// The number `n` of pin `<prefix><n>` (written plainly: no sign, no leading zeros).
pub fn pin_number(pin: &str, prefix: &str) -> Option<u32> {
    let digits = pin.strip_prefix(prefix)?;
    let n: u32 = digits.parse().ok()?;
    (n.to_string() == digits).then_some(n)
}

/// A node with control flow.
pub(crate) fn flow(
    op: &str,
    category: &str,
    docs: &str,
    (exec_in, exec_out): (&[&str], &[&str]),
    inputs: Vec<PinDef>,
    outputs: Vec<PinDef>,
) -> NodeDef {
    NodeDef {
        pure: false,
        exec_in: names(exec_in),
        exec_out: names(exec_out),
        ..pure(op, category, docs, inputs, outputs)
    }
}

/// An entry point.
fn event(op: &str, category: &str, docs: &str, exec_out: &[&str], outputs: Vec<PinDef>) -> NodeDef {
    NodeDef {
        event: true,
        ..flow(op, category, docs, (&[], exec_out), Vec::new(), outputs)
    }
}

/// The op of a placeholder for an untranslated source node (M5 5.12, `translate.scaffold`).
pub const PLACEHOLDER: &str = "translate.placeholder";

/// The first children a composite shows; it takes any number.
const CHILDREN: [&str; 4] = ["child0", "child1", "child2", "child3"];

/// `def`, with any number of `child<n>` outputs.
fn many_children(def: NodeDef) -> NodeDef {
    NodeDef {
        more_exec_out: Some("child".to_owned()),
        ..def
    }
}

/// A factor of a `behavior.option`: a response curve of one x.
fn curve(op: &str, formula: &str, params: &[&str]) -> NodeDef {
    let docs = format!(
        "A factor of a `behavior.option`: {formula}, kept in [0, 1]. x is blackboard `key`, a constant `value`, or the f32 output of the pure Function graph `graph`."
    );
    let source = [
        ("key", PinType::String),
        ("value", PinType::F32),
        ("graph", PinType::String),
    ];
    let source = source.map(|(name, ty)| pin(name, ty, false));
    let params = params.iter().map(|p| pin(p, PinType::F32, false));
    let inputs = source.into_iter().chain(params).collect();
    pure(op, "Utility", &docs, inputs, vec![out("out", PinType::F32)])
}

fn piecewise() -> NodeDef {
    let mut def = curve(
        "utility.piecewise",
        "straight lines through `points`, like `0 0, 0.5 1, 1 0`",
        &[],
    );
    def.inputs.push(req("points", PinType::String));
    def
}

fn core_nodes() -> Vec<NodeDef> {
    use PinType::*;
    let num = || Generic(GenericKind::Numeric);
    let scalar = || Generic(GenericKind::Scalar);
    let mut nodes = vec![
        event(
            "event.on_tick",
            "Events",
            "Runs every simulation tick for each entity the graph runs on.",
            &["out"],
            vec![out("entity", EntityId), out("dt", F32)],
        ),
        flow(
            "branch",
            "Flow",
            "Continues on `true` or `false`.",
            (&["in"], &["true", "false"]),
            vec![req("cond", Bool)],
            vec![],
        ),
        flow(
            "sequence",
            "Flow",
            "Runs `then0`, `then1` and `then2` in order.",
            (&["in"], &["then0", "then1", "then2"]),
            vec![],
            vec![],
        ),
        flow(
            "for_each",
            "Flow",
            "Runs `body` once per entity of `list`, then `done`.",
            (&["in"], &["body", "done"]),
            vec![req("list", List(Box::new(EntityId)))],
            vec![out("item", EntityId)],
        ),
        flow(
            "gate",
            "Flow",
            "Continues only while `open`.",
            (&["in"], &["out"]),
            vec![req("open", Bool)],
            vec![],
        ),
        flow(
            "query.each",
            "Queries",
            "Runs `body` once per entity that has every component in `with` and none in `without` (by name), then `done`.",
            (&["in"], &["body", "done"]),
            vec![
                req("with", List(Box::new(String))),
                pin("without", List(Box::new(String)), false),
            ],
            vec![out("entity", EntityId)],
        ),
        pure(
            "entity.self",
            "Entities",
            "The entity the graph runs on.",
            vec![],
            vec![out("entity", EntityId)],
        ),
        pure(
            "math.saturate",
            "Math",
            "Clamps to [0, 1].",
            vec![req("x", F32)],
            vec![out("out", F32)],
        ),
        pure(
            "math.lerp",
            "Math",
            "`a` + (`b` - `a`) × `t`.",
            vec![req("a", num()), req("b", num()), req("t", F32)],
            vec![out("out", num())],
        ),
        pure(
            "math.clamp",
            "Math",
            "`x` limited to [`lo`, `hi`].",
            vec![req("x", scalar()), req("lo", scalar()), req("hi", scalar())],
            vec![out("out", scalar())],
        ),
        pure(
            "math.neg",
            "Math",
            "-`x`.",
            vec![req("x", num())],
            vec![out("out", num())],
        ),
        pure(
            "math.abs",
            "Math",
            "|`x`|.",
            vec![req("x", scalar())],
            vec![out("out", scalar())],
        ),
        pure(
            "logic.not",
            "Logic",
            "Not `x`.",
            vec![req("x", Bool)],
            vec![out("out", Bool)],
        ),
        pure(
            "conv.i32_to_f32",
            "Conversions",
            "An integer as a number.",
            vec![req("x", I32)],
            vec![out("out", F32)],
        ),
        pure(
            "conv.f32_to_i32",
            "Conversions",
            "A number truncated toward zero.",
            vec![req("x", F32)],
            vec![out("out", I32)],
        ),
        pure(
            "conv.vec3",
            "Conversions",
            "A vector from its components.",
            vec![req("x", F32), req("y", F32), req("z", F32)],
            vec![out("out", Vec3)],
        ),
        pure(
            "conv.split_vec3",
            "Conversions",
            "A vector's components.",
            vec![req("v", Vec3)],
            vec![out("x", F32), out("y", F32), out("z", F32)],
        ),
        pure(
            "quat.from_euler",
            "Rotation",
            "A rotation by `yaw` about +Y, then `pitch` about +X, then `roll` about +Z (radians).",
            vec![req("yaw", F32), req("pitch", F32), req("roll", F32)],
            vec![out("out", Quat)],
        ),
        NodeDef {
            dynamic: true,
            pure: false,
            ..pure(
                PLACEHOLDER,
                "Translate",
                "An untranslated source node (its JSON in `source`): fails checking until replaced.",
                vec![req("source", String)],
                vec![],
            )
        },
        NodeDef {
            dynamic: true,
            ..pure(
                "graph.input",
                "Graph",
                "The graph's inputs (its signature).",
                vec![],
                vec![],
            )
        },
        NodeDef {
            dynamic: true,
            pure: false,
            ..pure(
                "graph.output",
                "Graph",
                "The graph's outputs (its signature).",
                vec![],
                vec![],
            )
        },
        event(
            "behavior.root",
            "Behavior",
            "A behavior tree's root.",
            &["child"],
            vec![],
        ),
        many_children(flow(
            "behavior.sequence",
            "Behavior",
            "Runs children in order until one fails.",
            (&["in"], &CHILDREN),
            vec![],
            vec![],
        )),
        many_children(flow(
            "behavior.selector",
            "Behavior",
            "Runs children in order until one succeeds.",
            (&["in"], &CHILDREN),
            vec![],
            vec![],
        )),
        flow(
            "behavior.succeed",
            "Behavior",
            "Succeeds at once.",
            (&["in"], &[]),
            vec![],
            vec![],
        ),
        curve(
            "utility.linear",
            "`slope` × x + `intercept` (1 and 0 if absent)",
            &["slope", "intercept"],
        ),
        curve(
            "utility.polynomial",
            "`slope` × (x − `x_shift`)^`exponent` + `y_shift` (1, 0, 2 and 0 if absent)",
            &["exponent", "slope", "x_shift", "y_shift"],
        ),
        curve(
            "utility.logistic",
            "an S from 0 to 1, crossing 0.5 at `midpoint` (0.5 if absent), as steep as `steepness` (10 if absent)",
            &["steepness", "midpoint"],
        ),
        curve(
            "utility.logit",
            "0.5 + `scale` × ln(x ÷ (1 − x)) (0.1 if absent)",
            &["scale"],
        ),
        piecewise(),
        pure(
            "utility.curve",
            "Utility",
            "A response curve of `x` (`linear`, `quadratic`, `logistic`, `inverse`), always in [0, 1].",
            vec![req("x", F32), pin("curve", String, false)],
            vec![out("out", F32)],
        ),
    ];
    nodes.extend(behavior_nodes());
    for (op, docs) in [
        ("add", "`a` + `b`."),
        ("sub", "`a` - `b`."),
        ("mul", "`a` × `b`."),
        ("div", "`a` ÷ `b`."),
    ] {
        nodes.push(pure(
            &format!("math.{op}"),
            "Math",
            docs,
            vec![req("a", num()), req("b", num())],
            vec![out("out", num())],
        ));
    }
    for (op, docs) in [("min", "The smaller."), ("max", "The larger.")] {
        nodes.push(pure(
            &format!("math.{op}"),
            "Math",
            docs,
            vec![req("a", scalar()), req("b", scalar())],
            vec![out("out", scalar())],
        ));
    }
    for (op, docs) in [
        ("gt", "`a` > `b`."),
        ("ge", "`a` ≥ `b`."),
        ("lt", "`a` < `b`."),
        ("le", "`a` ≤ `b`."),
        ("eq", "`a` = `b`."),
        ("ne", "`a` ≠ `b`."),
    ] {
        nodes.push(pure(
            &format!("math.{op}"),
            "Math",
            docs,
            vec![req("a", scalar()), req("b", scalar())],
            vec![out("out", Bool)],
        ));
    }
    for (op, docs) in [("and", "`a` and `b`."), ("or", "`a` or `b`.")] {
        nodes.push(pure(
            &format!("logic.{op}"),
            "Logic",
            docs,
            vec![req("a", Bool), req("b", Bool)],
            vec![out("out", Bool)],
        ));
    }
    nodes
}

/// The behavior-tree node set beyond root, sequence, selector and succeed (M4 4.12e): composites
/// (`child0`, `child1`, …), decorators (one `child`) and tasks, parameters as constant inputs.
fn behavior_nodes() -> Vec<NodeDef> {
    use PinType::{Bool, F32, I32, String};
    let composite = |op: &str, docs: &str, inputs| {
        let pins: (&[&str], &[&str]) = (&["in"], &CHILDREN);
        many_children(flow(op, "Behavior", docs, pins, inputs, vec![]))
    };
    let decorator = |op: &str, docs: &str, inputs| {
        flow(op, "Behavior", docs, (&["in"], &["child"]), inputs, vec![])
    };
    let task =
        |op: &str, docs: &str, inputs| flow(op, "Behavior", docs, (&["in"], &[]), inputs, vec![]);
    let text = |name: &str| req(name, String);
    let opt_text = |name: &str| pin(name, String, false);
    vec![
        composite(
            "behavior.parallel",
            "Runs every child at once; `policy` `all` (default: succeed when all do) or `one`.",
            vec![opt_text("policy")],
        ),
        composite(
            "behavior.random",
            "Runs one child picked at random (seeded); `weights` like `1, 2, 1` (default: equal).",
            vec![opt_text("weights")],
        ),
        composite(
            "behavior.utility",
            "Runs the `behavior.option` child that scores best. `momentum` favours the current one (0.2: by a fifth); `top_n` picks at random among the best few, by score.",
            vec![pin("momentum", F32, false), pin("top_n", I32, false)],
        ),
        NodeDef {
            more_inputs: Some(pin("factor", F32, false)),
            ..decorator(
                "behavior.option",
                "A choice of `behavior.utility`: its child, and how appealing it is: `weight` (1 if absent) × its factors (`factor0`, `factor1`, …), each linked from a `utility.` curve.",
                vec![
                    text("name"),
                    pin("weight", F32, false),
                    pin("factor0", F32, false),
                ],
            )
        },
        decorator(
            "behavior.condition",
            "Runs its child while blackboard `key` compares (`op`: eq, ne, lt, le, gt, ge, set, unset) with `value`; `abort`: none, self or lower.",
            vec![
                text("key"),
                opt_text("op"),
                opt_text("value"),
                opt_text("abort"),
            ],
        ),
        decorator(
            "behavior.cooldown",
            "Fails for `seconds` after its child finished.",
            vec![req("seconds", F32)],
        ),
        decorator(
            "behavior.loop",
            "Runs its child `count` times (0 or absent: forever) while it succeeds.",
            vec![pin("count", I32, false)],
        ),
        decorator(
            "behavior.time_limit",
            "Fails its child after `seconds`.",
            vec![req("seconds", F32)],
        ),
        decorator(
            "behavior.take_turn",
            "Runs its child only while the actor holds a turn from `pool` on the entity in `key`; fails while it waits. `cost` (default 1) counts toward the pool's limit.",
            vec![text("pool"), text("key"), pin("cost", I32, false)],
        ),
        decorator(
            "behavior.take_place",
            "Runs its child while the actor has a place on a circle of `radius` metres around the entity in `around`, shared evenly with others there; keeps the place in Vec3 `key`.",
            vec![text("around"), req("radius", F32), text("key")],
        ),
        decorator(
            "behavior.inverter",
            "Swaps its child's success and failure.",
            vec![],
        ),
        task(
            "behavior.move_to",
            "Walks (or with `run`, runs) to the entity or point in blackboard `key`; `follow` keeps up with one that moves.",
            vec![
                text("key"),
                pin("follow", Bool, false),
                pin("run", Bool, false),
            ],
        ),
        task(
            "behavior.wait",
            "Waits `seconds`.",
            vec![req("seconds", F32)],
        ),
        task(
            "behavior.play_anim",
            "Fires an animation-graph `trigger`.",
            vec![text("trigger")],
        ),
        task(
            "behavior.face",
            "Turns toward the entity or point in blackboard `key`, at `turn_speed` degrees a second (absent or 0: at once).",
            vec![text("key"), pin("turn_speed", F32, false)],
        ),
        task(
            "behavior.set_key",
            "Writes `value` (text, parsed by the key's type; absent: clears it) to blackboard `key`.",
            vec![text("key"), opt_text("value")],
        ),
        task(
            "behavior.cast",
            "Casts `skill` at the entity in blackboard `target_key` (raises `ai.Cast`).",
            vec![text("skill"), text("target_key")],
        ),
        task(
            "behavior.find_position",
            "Finds a place to stand with the position query `query` (a `.query.ron` path) and writes it to Vec3 `key`; fails if no point is left.",
            vec![text("query"), text("key")],
        ),
        task(
            "behavior.call",
            "Calls out `topic`, about the entity in `about_key` if given; those in range who answer it hear of it.",
            vec![text("topic"), pin("about_key", String, false)],
        ),
        task(
            "behavior.share",
            "Writes blackboard `key` on the group's noticeboard as `group_key`; members read it as `group.<group_key>`.",
            vec![text("key"), text("group_key")],
        ),
        task(
            "behavior.strafe",
            "Circles the entity or point in `key` at `radius` metres, watching it, for `seconds` (0 or absent: for ever).",
            vec![
                text("key"),
                req("radius", F32),
                pin("clockwise", Bool, false),
                pin("seconds", F32, false),
            ],
        ),
        task(
            "behavior.keep_distance",
            "Steps back from or up to the entity or point in `key`, watching it, until between `min` and `max` metres away.",
            vec![text("key"), req("min", F32), req("max", F32)],
        ),
        task(
            "behavior.dodge",
            "Leaves every `ai.Danger` area it has noticed by the shortest way; fails if it stands in none.",
            vec![],
        ),
        task(
            "behavior.flee",
            "Runs from the entity or point in `key` until `distance` metres away; fails when cornered.",
            vec![text("key"), req("distance", F32)],
        ),
        task(
            "behavior.patrol",
            "Walks the `ai.Route` of the entity in `route_key` (absent: its own) from the nearest point.",
            vec![pin("route_key", String, false)],
        ),
        task(
            "behavior.wander",
            "Walks to a random point within `radius` metres of the one in `around_key` (absent: where it stands).",
            vec![req("radius", F32), pin("around_key", String, false)],
        ),
        task(
            "behavior.investigate",
            "Goes to where the entity or point in `key` is or was last sensed, then looks around for `seconds`.",
            vec![text("key"), req("seconds", F32)],
        ),
        task(
            "behavior.stay_near",
            "Follows the entity or point in `key` whenever it is more than `distance` metres away; never ends by itself.",
            vec![text("key"), req("distance", F32)],
        ),
        task(
            "behavior.act",
            "Asks the game to carry out `action`, aimed at the entity in blackboard `target_key` if given (raises `ai.ActStarted`), and waits up to `limit_seconds` (default 10; 0: for ever) for its `ai.ActDone`.",
            vec![
                text("action"),
                opt_text("target_key"),
                pin("limit_seconds", F32, false),
            ],
        ),
        task(
            "behavior.use_action",
            "Does one of the actor's own actions (`ai.Actions`, from its profile) to the entity in blackboard `target_key`: drawn by weight from those that are on, off cooldown and in range, or up to `approach` metres out of it (default 0), once its turn comes up. Then as `behavior.act`.",
            vec![
                text("target_key"),
                pin("approach", F32, false),
                pin("limit_seconds", F32, false),
            ],
        ),
        task(
            "behavior.run_graph",
            "Asks graph module `graph` to run (raises `ai.Run`).",
            vec![text("graph")],
        ),
        task(
            "behavior.plan",
            "Asks the game's LLM (opt-in) to choose one of `options` (comma-separated) for `goal` into Text `key` within `deadline_ticks` (default 60); fails otherwise.",
            vec![
                text("goal"),
                text("options"),
                text("key"),
                pin("deadline_ticks", I32, false),
            ],
        ),
        task("behavior.fail", "Fails at once.", vec![]),
        task(
            "behavior.custom",
            "A task the program that hosts the tree carries out; the engine fails it.",
            vec![text("name")],
        ),
    ]
}

/// A `#[graph_node]` function as a node: `<category>.<name>`, output `out`.
fn from_fn(info: &GraphFnInfo) -> NodeDef {
    let op = format!("{}.{}", info.category.to_lowercase(), info.name);
    let inputs = info
        .inputs
        .iter()
        .map(|(name, ty)| req(name, PinType::of(ty)))
        .collect();
    let outputs = info
        .output
        .iter()
        .map(|ty| out("out", PinType::of(ty)))
        .collect();
    match info.pure {
        true => pure(&op, info.category, info.docs, inputs, outputs),
        false => flow(
            &op,
            info.category,
            info.docs,
            (&["in"], &["out"]),
            inputs,
            outputs,
        ),
    }
}

/// `get.<C>`, `set.<C>` and a getter and a setter per struct field.
fn component_nodes(r: &TypeRegistration) -> Vec<NodeDef> {
    let info = r.info();
    let name = info.name;
    let ty = PinType::Named(name.to_owned());
    let category = info.category.unwrap_or("Components");
    let entity = || pin("entity", PinType::EntityId, false);
    let mut nodes = vec![
        pure(
            &format!("get.{name}"),
            category,
            &format!("`{name}` of `entity` (default: the graph's entity)."),
            vec![entity()],
            vec![out("value", ty.clone())],
        ),
        flow(
            &format!("set.{name}"),
            category,
            &format!("Sets `{name}` on `entity` (default: the graph's entity)."),
            (&["in"], &["out"]),
            vec![entity(), req("value", ty)],
            vec![],
        ),
    ];
    for (field, ty, docs) in fields(r) {
        nodes.push(pure(
            &format!("get.{name}.{field}"),
            category,
            docs,
            vec![entity()],
            vec![out("value", ty.clone())],
        ));
        nodes.push(flow(
            &format!("set.{name}.{field}"),
            category,
            &format!("Sets `{name}.{field}` on `entity` (default: the graph's entity)."),
            (&["in"], &["out"]),
            vec![entity(), req("value", ty)],
            vec![],
        ));
    }
    nodes
}

/// A signal field's pin: its name, or `field_<name>` where that is a fixed pin's name.
pub(crate) fn field_pin(field: &str) -> String {
    match ["target", "entity", "signal"].contains(&field) {
        true => format!("field_{field}"),
        false => field.to_owned(),
    }
}

/// A struct's fields: (name, pin type, docs); none for other shapes.
fn fields(r: &TypeRegistration) -> Vec<(&'static str, PinType, &'static str)> {
    match &r.info().shape {
        Shape::Struct { fields, .. } => fields
            .iter()
            .map(|f| (f.name, PinType::of(&f.ty), f.docs))
            .collect(),
        _ => Vec::new(),
    }
}

/// `raise.<S>` (from the signal's fields) and `on.<S>` (with them).
fn signal_nodes(r: &TypeRegistration) -> Vec<NodeDef> {
    let info = r.info();
    let name = info.name;
    let ty = PinType::Named(name.to_owned());
    let category = info.category.unwrap_or("Signals");
    let mut raise_inputs = vec![req("target", PinType::EntityId)];
    let mut on_outputs = vec![out("entity", PinType::EntityId), out("signal", ty)];
    for (field, ty, _) in fields(r) {
        raise_inputs.push(req(&field_pin(field), ty.clone()));
        on_outputs.push(out(&field_pin(field), ty));
    }
    vec![
        flow(
            &format!("raise.{name}"),
            category,
            &format!("Raises `{name}` on `target` (delivered next tick)."),
            (&["in"], &["out"]),
            raise_inputs,
            vec![],
        ),
        event(
            &format!("on.{name}"),
            category,
            &format!("Runs when an entity receives `{name}`."),
            &["out"],
            on_outputs,
        ),
    ]
}
