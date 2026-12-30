//! Behavior tree assets (M4 4.12, M3): nodes in a flat, depth-first array; each node records
//! where its subtree ends, so children are found by skipping subtrees.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::utility::{Selection, UtilityOption};
use crate::{BbType, BbValue};

/// When a condition is checked again while something runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum Abort {
    /// Only when entered.
    #[default]
    None,
    /// While its own child runs: it stops the child when it no longer holds.
    SelfOnly,
    /// While lower-priority siblings run: it interrupts them when it starts to hold.
    Lower,
}

/// How a condition compares a key with a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum CmpOp {
    /// Equal.
    Eq,
    /// Not equal.
    Ne,
    /// Less (numbers).
    Lt,
    /// Less or equal.
    Le,
    /// Greater.
    Gt,
    /// Greater or equal.
    Ge,
    /// The key has a value.
    IsSet,
    /// The key has none.
    NotSet,
}

/// When a parallel node finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ParallelPolicy {
    /// Succeeds when every child has; fails when one does.
    All,
    /// Succeeds when one child does; fails when every child has.
    One,
}

/// How fast an actor goes: its `ai.Moves` speeds, or its `NavAgent`'s own without them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Pace")]
pub enum Pace {
    /// Walking.
    #[default]
    Walk,
    /// Running.
    Run,
}

/// What a leaf does. Built in: `Wait`, `SetBlackboard`, `Succeed`, `Fail`; the rest go to the
/// task host (the engine, or a test's).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TaskKind {
    /// Walk to the entity or point in a key (succeeds on arrival).
    MoveTo {
        /// The key.
        key: String,
        /// Keep up with a target that moves. An actor with a memory of it goes to where it last
        /// sensed it, and fails when it forgets.
        #[serde(default, skip_serializing_if = "is_default")]
        follow: bool,
        /// How fast.
        #[serde(default, skip_serializing_if = "is_default")]
        pace: Pace,
    },
    /// Circle the entity or point in a key, watching it.
    Strafe {
        /// The key.
        key: String,
        /// Metres.
        radius: f32,
        /// Which way round, seen from above.
        #[serde(default, skip_serializing_if = "is_default")]
        clockwise: bool,
        /// Seconds until it succeeds (0: never). It fails where the way is blocked.
        #[serde(default, skip_serializing_if = "is_default")]
        seconds: f32,
    },
    /// Step back from, or up to, the entity or point in a key, watching it. Succeeds once between
    /// the distances.
    KeepDistance {
        /// The key.
        key: String,
        /// Metres.
        min: f32,
        /// Metres.
        max: f32,
    },
    /// Leave every `ai.Danger` it has noticed, by the shortest way. Fails if it stands in none, or
    /// has no way out.
    Dodge,
    /// Run from the entity or point in a key until `distance` away. Fails when cornered.
    Flee {
        /// The key.
        key: String,
        /// Metres.
        distance: f32,
    },
    /// Walk an `ai.Route`, from its nearest point.
    Patrol {
        /// The `Entity` key holding the entity with the route (empty: the actor's own).
        #[serde(default, skip_serializing_if = "is_default")]
        route_key: String,
    },
    /// Walk to a random point.
    Wander {
        /// Metres from the middle.
        radius: f32,
        /// The key holding the middle (empty: where it stands as it starts).
        #[serde(default, skip_serializing_if = "is_default")]
        around_key: String,
    },
    /// Go to where the entity or point in a key is or was last sensed, then look around.
    Investigate {
        /// The key.
        key: String,
        /// Seconds to look around.
        seconds: f32,
    },
    /// Follow the entity or point in a key whenever it is too far away. Never ends by itself.
    StayNear {
        /// The key.
        key: String,
        /// Metres.
        distance: f32,
    },
    /// Wait some seconds.
    Wait {
        /// Seconds.
        seconds: f32,
    },
    /// Fire an animation graph trigger.
    PlayAnim {
        /// The trigger.
        trigger: String,
    },
    /// Turn toward the entity or point in a key.
    FaceTarget {
        /// The key.
        key: String,
        /// Degrees a second (0: at once). The task runs until it faces the target.
        #[serde(default, skip_serializing_if = "is_default")]
        turn_speed: f32,
    },
    /// Write a key.
    SetBlackboard {
        /// The key.
        key: String,
        /// The value.
        value: BbValue,
    },
    /// Cast a skill at the entity in a key (raises `ai.Cast`).
    CastSkill {
        /// The skill.
        skill: String,
        /// The key holding the target.
        target_key: String,
    },
    /// Find a place to stand: runs a position query over some ticks and writes its best point (fails
    /// if none is left).
    FindPosition {
        /// The query's project path (`ai/flank.query.ron`).
        query: String,
        /// The `Vec3` key its best point is written to.
        key: String,
    },
    /// Ask the game to carry out an action: raises `ai.ActStarted` and runs until the game answers
    /// `ai.ActDone`; dropped, it raises `ai.ActAborted`.
    Act {
        /// Its name (only the game knows what it means).
        action: String,
        /// The `Entity` key holding its target (empty: none). The task fails while the key is unset.
        #[serde(default, skip_serializing_if = "is_default")]
        target_key: String,
        /// Seconds to wait for the answer before failing (0: for ever).
        #[serde(default = "act_limit")]
        limit_seconds: f32,
    },
    /// Do one of the actor's listed actions (`ai.Actions`) to someone: drawn by weight from those
    /// that are on, off cooldown, in range and whose turn comes up. Then as `Act`.
    UseAction {
        /// The `Entity` key holding its target.
        target_key: String,
        /// Metres it may walk to get in range (0: none).
        #[serde(default, skip_serializing_if = "is_default")]
        approach: f32,
        /// Seconds to wait for the game's answer before failing (0: for ever).
        #[serde(default = "act_limit")]
        limit_seconds: f32,
    },
    /// Call out a topic (raises `ai.Called`): those in range who answer it hear of it.
    Call {
        /// The topic (only the game knows what it means).
        topic: String,
        /// The `Entity` key holding whom it is about (empty: nobody). The task fails while the key
        /// is unset.
        #[serde(default, skip_serializing_if = "is_default")]
        about_key: String,
    },
    /// Write a key's value on the actor's group's noticeboard (fails without a group).
    Share {
        /// The actor's own key.
        key: String,
        /// The noticeboard's key.
        group_key: String,
    },
    /// Ask a graph to run (raises `ai.Run`).
    RunGraph {
        /// The graph module.
        graph: String,
    },
    /// Ask the LLM planner (opt-in), failing over to the tree on anything but a valid, timely plan.
    Plan {
        /// What to plan for.
        goal: String,
        /// Ticks to wait.
        deadline_ticks: u32,
        /// The actions it may choose (the answer's schema allows only these).
        options: Vec<String>,
        /// The `Text` key the chosen action is written to.
        key: String,
    },
    /// Succeed.
    Succeed,
    /// Fail.
    Fail,
    /// A host-defined task.
    Custom {
        /// Its name.
        name: String,
    },
}

/// Seconds an `Act` waits by default.
pub(crate) fn act_limit() -> f32 {
    10.0
}

fn one() -> u32 {
    1
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl TaskKind {
    /// Whether a move's distances and times make sense.
    fn sizes_ok(&self) -> bool {
        let above = |v: f32| v.is_finite() && v > 0.0;
        let from = |v: f32| v.is_finite() && v >= 0.0;
        match self {
            Self::Strafe {
                radius, seconds, ..
            } => above(*radius) && from(*seconds),
            Self::KeepDistance { min, max, .. } => from(*min) && above(*max) && min < max,
            Self::Flee { distance, .. } | Self::StayNear { distance, .. } => above(*distance),
            Self::Wander { radius, .. } => above(*radius),
            Self::Investigate { seconds, .. } => from(*seconds),
            Self::UseAction {
                approach,
                limit_seconds,
                ..
            } => from(*approach) && from(*limit_seconds),
            _ => true,
        }
    }
}

/// A node's kind and parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum NodeKind {
    /// Children in order until one fails.
    Sequence,
    /// Children in order until one succeeds.
    Selector,
    /// Every child at once.
    Parallel {
        /// When it finishes.
        policy: ParallelPolicy,
    },
    /// The child whose option scores best (one option per child).
    UtilitySelector {
        /// The options, in child order.
        options: Vec<UtilityOption>,
        /// How the winner is picked.
        selection: Selection,
    },
    /// A child picked at random (one weight per child; seeded).
    RandomSelector {
        /// Weights, in child order.
        weights: Vec<f32>,
    },
    /// Runs its child while a key compares true with a value.
    Condition {
        /// The key.
        key: String,
        /// The comparison.
        op: CmpOp,
        /// The value.
        value: BbValue,
        /// When it is checked again.
        abort: Abort,
    },
    /// Fails for some seconds after its child finished.
    Cooldown {
        /// Seconds.
        seconds: f32,
    },
    /// Runs its child `count` times (0: forever) while it succeeds.
    Loop {
        /// Times.
        count: u32,
    },
    /// Fails its child after some seconds.
    TimeLimit {
        /// Seconds.
        seconds: f32,
    },
    /// Runs its child only while the actor holds a turn from a pool; fails while it waits for one.
    /// Under a selector, the turn interrupts whatever lower branch ran meanwhile.
    TakeTurn {
        /// The pool's name in the entity's `ai.TurnPools`.
        pool: String,
        /// The `Entity` key holding whose pool it is.
        key: String,
        /// What the turn counts toward the pool's limit.
        #[serde(default = "one")]
        cost: u32,
    },
    /// Runs its child while the actor has a place on a circle shared with everyone who takes one
    /// around the same entity at the same radius; keeps the place's position in a key.
    TakePlace {
        /// The `Entity` key holding what the circle is around.
        around: String,
        /// Metres.
        radius: f32,
        /// The `Vec3` key the place is written to.
        key: String,
    },
    /// Swaps its child's success and failure.
    Inverter,
    /// A leaf.
    Task(TaskKind),
}

impl NodeKind {
    /// How many children it takes: `(min, max)`.
    pub(crate) fn arity(&self) -> (usize, usize) {
        match self {
            Self::Sequence
            | Self::Selector
            | Self::Parallel { .. }
            | Self::UtilitySelector { .. }
            | Self::RandomSelector { .. } => (1, usize::MAX),
            Self::Condition { .. }
            | Self::Cooldown { .. }
            | Self::Loop { .. }
            | Self::TimeLimit { .. }
            | Self::TakeTurn { .. }
            | Self::TakePlace { .. }
            | Self::Inverter => (1, 1),
            Self::Task(_) => (0, 0),
        }
    }
}

/// A node in the flat array.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct BtNode {
    /// What it is.
    pub kind: NodeKind,
    /// One past the last node of its subtree.
    pub end: u32,
    /// What someone calls it (only for people and agents to read).
    #[serde(default, skip_serializing_if = "is_default")]
    pub name: String,
}

/// A behavior tree: its blackboard keys and its nodes (index 0 is the root).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.BehaviorTree")]
pub struct BehaviorTree {
    /// Blackboard keys and their types.
    pub keys: BTreeMap<String, BbType>,
    /// Nodes, depth first.
    pub nodes: Vec<BtNode>,
}

/// A tree written as nested nodes (flattened by [`BehaviorTree::build`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    kind: NodeKind,
    name: String,
    children: Vec<Spec>,
}

impl Spec {
    /// A node of `kind` with no children.
    pub fn new(kind: NodeKind) -> Self {
        Self {
            kind,
            name: String::new(),
            children: Vec::new(),
        }
    }

    /// Called `name`.
    #[must_use]
    pub fn named(mut self, name: &str) -> Self {
        name.clone_into(&mut self.name);
        self
    }

    /// With `children`.
    #[must_use]
    pub fn children(mut self, children: Vec<Spec>) -> Self {
        self.children = children;
        self
    }
}

/// Why a tree is malformed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("behavior tree node {node}: {message}")]
pub struct TreeError {
    /// The node's index.
    pub node: u32,
    /// What's wrong.
    pub message: String,
}

impl BehaviorTree {
    /// Flattens and validates `root` over the declared `keys`.
    pub fn build(keys: BTreeMap<String, BbType>, root: Spec) -> Result<Self, TreeError> {
        let mut nodes = Vec::new();
        flatten(root, &mut nodes);
        let tree = Self { keys, nodes };
        tree.validate()?;
        Ok(tree)
    }

    /// The children of node `i`, in order.
    pub fn children(&self, i: u32) -> impl Iterator<Item = u32> + '_ {
        let end = self.nodes[i as usize].end;
        let mut next = i + 1;
        std::iter::from_fn(move || {
            (next < end).then(|| {
                let child = next;
                next = self.nodes[child as usize].end;
                child
            })
        })
    }

    /// Arity, declared keys, option counts and finite parameters.
    pub fn validate(&self) -> Result<(), TreeError> {
        if self.nodes.is_empty() {
            return Err(TreeError {
                node: 0,
                message: "a tree needs a root".into(),
            });
        }
        for (i, node) in self.nodes.iter().enumerate() {
            let i = i as u32;
            let fail = |message: String| Err(TreeError { node: i, message });
            let count = self.children(i).count();
            let (min, max) = node.kind.arity();
            if count < min || count > max {
                return fail(format!(
                    "{:?} takes {min}..{max} children, has {count}",
                    node.kind
                ));
            }
            if let Some(key) = keys_of(&node.kind)
                .into_iter()
                .find(|k| !self.keys.contains_key(*k))
            {
                return fail(format!("blackboard key {key:?} isn't declared"));
            }
            match &node.kind {
                NodeKind::UtilitySelector { options, .. } if options.len() != count => {
                    return fail(format!("{} options for {count} children", options.len()));
                }
                NodeKind::RandomSelector { weights }
                    if weights.len() != count
                        || weights.iter().any(|w| !(w.is_finite() && *w >= 0.0)) =>
                {
                    return fail(format!("needs {count} finite, non-negative weights"));
                }
                NodeKind::Cooldown { seconds }
                | NodeKind::TimeLimit { seconds }
                | NodeKind::Task(
                    TaskKind::Wait { seconds }
                    | TaskKind::Act {
                        limit_seconds: seconds,
                        ..
                    },
                ) if !(seconds.is_finite() && *seconds >= 0.0) => {
                    return fail("seconds must be finite and non-negative".into());
                }
                NodeKind::TakeTurn { pool, key, cost }
                    if pool.is_empty()
                        || *cost == 0
                        || self.keys.get(key) != Some(&BbType::Entity) =>
                {
                    return fail(format!(
                        "a turn needs a pool name, a cost of at least 1 and an Entity key ({key:?})"
                    ));
                }
                NodeKind::TakePlace {
                    around,
                    radius,
                    key,
                } if !(radius.is_finite() && *radius > 0.0)
                    || self.keys.get(around) != Some(&BbType::Entity)
                    || self.keys.get(key) != Some(&BbType::Vec3) =>
                {
                    return fail(format!(
                        "a place needs an Entity key ({around:?}), a radius above 0 and a Vec3 key ({key:?})"
                    ));
                }
                NodeKind::Task(TaskKind::Call { topic, about_key })
                    if topic.is_empty()
                        || (!about_key.is_empty()
                            && self.keys.get(about_key) != Some(&BbType::Entity)) =>
                {
                    return fail(format!(
                        "a call needs a topic, and an Entity key if it is about someone ({about_key:?})"
                    ));
                }
                NodeKind::Task(TaskKind::Share { group_key, .. }) if group_key.is_empty() => {
                    return fail("sharing needs a noticeboard key".into());
                }
                NodeKind::Task(task) if !task.sizes_ok() => {
                    return fail(format!(
                        "distances and times must be finite and above 0: {task:?}"
                    ));
                }
                NodeKind::Task(TaskKind::Patrol { route_key })
                    if !route_key.is_empty()
                        && self.keys.get(route_key) != Some(&BbType::Entity) =>
                {
                    return fail(format!("a route's key {route_key:?} must be an Entity"));
                }
                NodeKind::Task(TaskKind::FaceTarget { turn_speed, .. })
                    if !(turn_speed.is_finite() && *turn_speed >= 0.0) =>
                {
                    return fail("turn_speed must be finite and non-negative".into());
                }
                NodeKind::Task(TaskKind::FindPosition { key, .. })
                    if self.keys.get(key) != Some(&BbType::Vec3) =>
                {
                    return fail(format!("a found position's key {key:?} must be a Vec3"));
                }
                NodeKind::Task(TaskKind::UseAction { target_key, .. })
                    if self.keys.get(target_key) != Some(&BbType::Entity) =>
                {
                    return fail(format!(
                        "an action's target key {target_key:?} must be an Entity"
                    ));
                }
                NodeKind::Task(TaskKind::Act { action, .. }) if action.is_empty() => {
                    return fail("an act needs an action name".into());
                }
                NodeKind::Task(TaskKind::Act { target_key, .. })
                    if !target_key.is_empty()
                        && self.keys.get(target_key) != Some(&BbType::Entity) =>
                {
                    return fail(format!(
                        "an act's target key {target_key:?} must be an Entity"
                    ));
                }
                NodeKind::Task(TaskKind::Plan { options, key, .. })
                    if options.is_empty() || self.keys.get(key) != Some(&BbType::Text) =>
                {
                    return fail(format!("a plan needs actions and a Text key ({key:?})"));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn flatten(spec: Spec, nodes: &mut Vec<BtNode>) {
    let at = nodes.len();
    nodes.push(BtNode {
        kind: spec.kind,
        end: 0,
        name: spec.name,
    });
    for child in spec.children {
        flatten(child, nodes);
    }
    nodes[at].end = nodes.len() as u32;
}

/// The blackboard keys a node reads or writes.
fn keys_of(kind: &NodeKind) -> Vec<&str> {
    match kind {
        NodeKind::Condition { key, .. } | NodeKind::TakeTurn { key, .. } => vec![key],
        NodeKind::Task(
            TaskKind::MoveTo { key, .. }
            | TaskKind::FaceTarget { key, .. }
            | TaskKind::FindPosition { key, .. }
            | TaskKind::Share { key, .. }
            | TaskKind::Strafe { key, .. }
            | TaskKind::KeepDistance { key, .. }
            | TaskKind::Flee { key, .. }
            | TaskKind::Investigate { key, .. }
            | TaskKind::StayNear { key, .. }
            | TaskKind::SetBlackboard { key, .. },
        ) => vec![key],
        NodeKind::TakePlace { around, key, .. } => vec![around, key],
        NodeKind::Task(
            TaskKind::Call { about_key: key, .. }
            | TaskKind::Patrol { route_key: key }
            | TaskKind::Wander {
                around_key: key, ..
            },
        ) if !key.is_empty() => vec![key],
        NodeKind::Task(
            TaskKind::CastSkill { target_key, .. } | TaskKind::UseAction { target_key, .. },
        ) => vec![target_key],
        NodeKind::Task(TaskKind::Act { target_key, .. }) if !target_key.is_empty() => {
            vec![target_key]
        }
        NodeKind::Task(TaskKind::Plan { key, .. }) => vec![key],
        NodeKind::UtilitySelector { options, .. } => {
            options.iter().flat_map(|o| o.keys()).collect()
        }
        _ => Vec::new(),
    }
}
