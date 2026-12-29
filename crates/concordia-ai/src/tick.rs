//! Ticking a behavior tree (M4 4.12, M3–M4). Composites keep memory (a running child resumes);
//! conditions re-check per their `abort` mode, so a blackboard change interrupts what it should
//! (Colledanchise & Ögren semantics; UE-style abort modes). Choices are recorded as decisions.

use concordia_core::rng::SimRng;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::choosing::WantedAction;
use crate::history::Happened;
use crate::utility::{Selection, UtilityOption, choose, score};
use crate::{Abort, BbValue, BehaviorTree, Blackboard, CmpOp, NodeKind, ParallelPolicy, TaskKind};

/// A node's result this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Status {
    /// Done, well.
    Success,
    /// Done, badly.
    Failure,
    /// Not done yet.
    Running,
}

/// One node's memory between ticks.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct NodeMem {
    /// It is running (resumes next tick).
    pub running: bool,
    /// The running child (composites).
    pub cursor: u32,
    /// When it started (waits, time limits), in tree seconds.
    pub start: f32,
    /// When it may run again (cooldowns).
    pub until: f32,
    /// Iterations (loops).
    pub count: u32,
    /// The last chosen child (selectors), for decisions.
    pub choice: Option<u32>,
    /// A parallel child's finished result this activation: 0 none, 1 success, 2 failure.
    pub done: u8,
}

/// An agent's tree state: its clock and each node's memory.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.BtState", category = "AI", default)]
pub struct BtState {
    /// Seconds the tree has run.
    pub time: f32,
    /// The last tick the agent thought (0: never; time slicing catches up from it).
    pub last_tick: u64,
    /// Per node, in tree order.
    pub nodes: Vec<NodeMem>,
}

impl NodeMem {
    /// Ends its activation (cooldowns and last choices are kept).
    fn finish(&mut self) {
        self.running = false;
        self.cursor = 0;
        self.count = 0;
    }
}

/// Stops every running node of `i`'s subtree.
fn abort_subtree(
    tree: &BehaviorTree,
    state: &mut BtState,
    host: &mut dyn TaskHost,
    i: u32,
    why: &'static str,
) {
    for j in i..tree.nodes[i as usize].end {
        let mem = &mut state.nodes[j as usize];
        mem.done = 0;
        if mem.running {
            mem.finish();
            if let NodeKind::Task(task) = &tree.nodes[j as usize].kind {
                if !builtin(task) {
                    host.abort(j, task);
                }
                host.log(Happened::Stopped { node: j, why });
            }
        }
    }
}

/// Stops the whole tree. It decides afresh from its root next time; cooldowns keep counting.
pub(crate) fn stop(tree: &BehaviorTree, state: &mut BtState, host: &mut dyn TaskHost) {
    if state.nodes.len() != tree.nodes.len() {
        return;
    }
    abort_subtree(
        tree,
        state,
        host,
        0,
        "switched off, or another brain or profile",
    );
    for mem in &mut state.nodes {
        mem.choice = None;
    }
}

impl BtState {
    /// A fresh state for `tree`.
    pub fn new(tree: &BehaviorTree) -> Self {
        Self {
            time: 0.0,
            last_tick: 0,
            nodes: vec![NodeMem::default(); tree.nodes.len()],
        }
    }

    /// The running path: every running node, in tree order.
    pub fn running(&self) -> Vec<u32> {
        (0..self.nodes.len() as u32)
            .filter(|&i| self.nodes[i as usize].running)
            .collect()
    }
}

/// A choice the tree made (raised as `ai.Decision` by the engine, D8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Decision {
    /// The choosing node (a selector), or the task that started.
    pub node: u32,
    /// The child chosen (0 for a task).
    pub choice: u32,
    /// Why: `selector`, `utility`, `random` or `task`.
    pub reason: String,
}

/// What a `TakeTurn` node asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WantedTurn<'a> {
    /// The pool's name.
    pub pool: &'a str,
    /// The blackboard key holding whose pool it is.
    pub key: &'a str,
    /// What the turn costs.
    pub cost: u32,
}

/// What a `TakePlace` node asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WantedPlace<'a> {
    /// The blackboard key holding what the circle is around.
    pub around: &'a str,
    /// Its radius in metres.
    pub radius: f32,
}

/// What has become of an actor's place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaceNow {
    /// It will have one shortly.
    Coming,
    /// Here.
    At([f32; 3]),
    /// What it was around is gone.
    Gone,
}

/// Runs the tasks the tree doesn't run itself (movement, animation, signals: the engine).
pub trait TaskHost {
    /// Starts task node `node`; its first status.
    fn start(&mut self, node: u32, task: &TaskKind, bb: &mut Blackboard) -> Status;
    /// Continues a running task.
    fn update(&mut self, node: u32, task: &TaskKind, bb: &mut Blackboard) -> Status;
    /// Stops a running task early.
    fn abort(&mut self, node: u32, task: &TaskKind);
    /// Whether `TakeTurn` node `node` may start; if not, it waits in the pool's queue for as long
    /// as this is asked every time the actor thinks. A host without pools always says yes.
    fn take_turn(&mut self, _node: u32, _wanted: WantedTurn<'_>, _bb: &Blackboard) -> bool {
        true
    }
    /// Whether `UseAction` node `node` has an action it can start now; it may have to wait for the
    /// action's turn, as for [`Self::take_turn`]. A host without actions always says yes.
    fn action_ready(&mut self, _node: u32, _wanted: WantedAction<'_>, _bb: &Blackboard) -> bool {
        true
    }
    /// Asks for a place for `TakePlace` node `node`; whether it can have one.
    fn take_place(&mut self, _node: u32, _wanted: WantedPlace<'_>, _bb: &Blackboard) -> bool {
        false
    }
    /// The place of running `TakePlace` node `node`.
    fn place(&self, _node: u32) -> PlaceNow {
        PlaceNow::Gone
    }
    /// The output of the pure Function graph at `path`, its inputs read from the blackboard. A
    /// host without graphs says 0.
    fn score_graph(&self, _path: &str, _bb: &Blackboard) -> f32 {
        0.0
    }
    /// Hears what the tree does, for the actor's history.
    fn log(&mut self, _happened: Happened) {}
    /// Whether running `TakeTurn` node `node` still has its turn.
    fn has_turn(&self, _node: u32) -> bool {
        true
    }
}

/// One tick of one agent's tree.
pub struct Ticker<'a> {
    /// The tree.
    pub tree: &'a BehaviorTree,
    /// Its state.
    pub state: &'a mut BtState,
    /// Its blackboard.
    pub bb: &'a mut Blackboard,
    /// What runs the tasks.
    pub host: &'a mut dyn TaskHost,
    /// Seeded randomness.
    pub rng: &'a mut SimRng,
    /// Seconds this tick.
    pub dt: f32,
    /// Choices made this tick.
    pub decisions: &'a mut Vec<Decision>,
}

const EPS: f32 = 1e-6;

impl Ticker<'_> {
    /// Ticks the tree from its root.
    pub fn tick(&mut self) -> Status {
        if self.state.nodes.len() != self.tree.nodes.len() {
            let last_tick = self.state.last_tick;
            *self.state = BtState::new(self.tree);
            self.state.last_tick = last_tick;
        }
        self.state.time += self.dt;
        self.exec(0)
    }

    fn mem(&mut self, i: u32) -> &mut NodeMem {
        &mut self.state.nodes[i as usize]
    }

    fn children(&self, i: u32) -> Vec<u32> {
        self.tree.children(i).collect()
    }

    fn finish(&mut self, i: u32) {
        self.mem(i).finish();
    }

    fn abort(&mut self, i: u32, why: &'static str) {
        abort_subtree(self.tree, self.state, self.host, i, why);
    }

    fn decide(&mut self, node: u32, choice: u32, reason: &'static str, scores: Vec<f32>) {
        if self.mem(node).choice != Some(choice) {
            self.host.log(Happened::Chose {
                node,
                child: choice,
                how: reason,
                scores,
            });
            self.mem(node).choice = Some(choice);
            self.decisions.push(Decision {
                node,
                choice,
                reason: reason.to_owned(),
            });
        }
    }

    fn exec(&mut self, i: u32) -> Status {
        let tree = self.tree;
        match &tree.nodes[i as usize].kind {
            NodeKind::Sequence => self.sequence(i),
            NodeKind::Selector => self.selector(i),
            NodeKind::Parallel { policy } => self.parallel(i, *policy),
            NodeKind::UtilitySelector { options, selection } => self.utility(i, options, selection),
            NodeKind::RandomSelector { weights } => self.random(i, weights),
            NodeKind::Condition { abort, .. } => self.condition(i, *abort),
            NodeKind::Cooldown { seconds } => self.cooldown(i, *seconds),
            NodeKind::Loop { count } => self.repeat(i, *count),
            NodeKind::TimeLimit { seconds } => self.time_limit(i, *seconds),
            NodeKind::TakeTurn { .. } => self.take_turn(i),
            NodeKind::TakePlace {
                around,
                radius,
                key,
            } => {
                let radius = *radius;
                self.take_place(i, WantedPlace { around, radius }, key)
            }
            NodeKind::Inverter => match self.exec(i + 1) {
                Status::Success => Status::Failure,
                Status::Failure => Status::Success,
                Status::Running => Status::Running,
            },
            NodeKind::Task(task) => self.task(i, task),
        }
    }

    /// Children in order until one fails; a running child resumes.
    fn sequence(&mut self, i: u32) -> Status {
        let children = self.children(i);
        let mut k = if self.mem(i).running {
            self.mem(i).cursor as usize
        } else {
            0
        };
        while k < children.len() {
            match self.exec(children[k]) {
                Status::Running => {
                    let m = self.mem(i);
                    m.running = true;
                    m.cursor = k as u32;
                    return Status::Running;
                }
                Status::Failure => {
                    self.finish(i);
                    return Status::Failure;
                }
                Status::Success => k += 1,
            }
        }
        self.finish(i);
        Status::Success
    }

    /// Children in order until one succeeds; a higher-priority `Lower` condition that starts to
    /// hold, or a turn that comes up, interrupts the running child.
    fn selector(&mut self, i: u32) -> Status {
        let children = self.children(i);
        let mut k = if self.mem(i).running {
            self.mem(i).cursor as usize
        } else {
            0
        };
        if self.mem(i).running
            && let Some(j) = (0..k).find(|&j| self.interrupts(children[j]))
        {
            self.abort(children[k], "a branch before it took over");
            k = j;
        }
        while k < children.len() {
            match self.exec(children[k]) {
                Status::Failure => k += 1,
                status => {
                    self.decide(i, k as u32, "selector", Vec::new());
                    if status == Status::Running {
                        let m = self.mem(i);
                        m.running = true;
                        m.cursor = k as u32;
                    } else {
                        self.finish(i);
                    }
                    return status;
                }
            }
        }
        self.finish(i);
        Status::Failure
    }

    /// Whether higher-priority child `c` should take over from the running one.
    fn interrupts(&mut self, c: u32) -> bool {
        match self.turn_ready(c) {
            Some(ready) => ready,
            None => self.lower_abort_holds(c),
        }
    }

    /// For a `TakeTurn` or `UseAction` at `i`, or below it through conditions, cooldowns, loops and time limits:
    /// whether it could start now. If only the turn is missing, asks for it.
    fn turn_ready(&mut self, i: u32) -> Option<bool> {
        let tree = self.tree;
        let kind = |n: u32| &tree.nodes[n as usize].kind;
        let passes = |n: &u32| {
            matches!(
                kind(*n),
                NodeKind::Condition { .. }
                    | NodeKind::Cooldown { .. }
                    | NodeKind::Loop { .. }
                    | NodeKind::TimeLimit { .. }
            )
        };
        let turn = i + (i..).take_while(passes).count() as u32;
        if !matches!(
            kind(turn),
            NodeKind::TakeTurn { .. } | NodeKind::Task(TaskKind::UseAction { .. })
        ) {
            return None;
        }
        let open = (i..turn).all(|n| match kind(n) {
            NodeKind::Condition { .. } => self.holds(n),
            NodeKind::Cooldown { .. } => self.cooled(n),
            _ => true,
        });
        Some(
            open && match kind(turn) {
                NodeKind::TakeTurn { pool, key, cost } => {
                    let cost = *cost;
                    let wanted = WantedTurn { pool, key, cost };
                    self.host.take_turn(turn, wanted, self.bb)
                }
                NodeKind::Task(TaskKind::UseAction {
                    target_key,
                    approach,
                    ..
                }) => {
                    let approach = *approach;
                    let wanted = WantedAction {
                        target_key,
                        approach,
                    };
                    self.host.action_ready(turn, wanted, self.bb)
                }
                _ => false,
            },
        )
    }

    /// Runs the child while the actor holds a turn.
    fn take_turn(&mut self, i: u32) -> Status {
        if !self.mem(i).running {
            if self.turn_ready(i) != Some(true) {
                return Status::Failure;
            }
        } else if !self.host.has_turn(i) {
            self.abort(i + 1, "its turn was taken back");
            self.finish(i);
            return Status::Failure;
        }
        let status = self.exec(i + 1);
        self.mem(i).running = status == Status::Running;
        status
    }

    /// Runs the child while the actor has a place, with the place's position in `key`.
    fn take_place(&mut self, i: u32, wanted: WantedPlace<'_>, key: &str) -> Status {
        if !self.mem(i).running && !self.host.take_place(i, wanted, self.bb) {
            return Status::Failure;
        }
        self.mem(i).running = true;
        let at = match self.host.place(i) {
            PlaceNow::Coming => return Status::Running,
            PlaceNow::At(at) => at,
            PlaceNow::Gone => {
                self.abort(i + 1, "its place is gone");
                self.finish(i);
                return Status::Failure;
            }
        };
        let status = match self.bb.set(key, BbValue::Vec3(at)) {
            Ok(()) => self.exec(i + 1),
            Err(_) => Status::Failure,
        };
        self.mem(i).running = status == Status::Running;
        status
    }

    fn lower_abort_holds(&self, c: u32) -> bool {
        matches!(
            self.tree.nodes[c as usize].kind,
            NodeKind::Condition {
                abort: Abort::Lower,
                ..
            }
        ) && self.holds(c)
    }

    /// Every child each tick until the policy decides.
    fn parallel(&mut self, i: u32, policy: ParallelPolicy) -> Status {
        let children = self.children(i);
        let (mut succeeded, mut failed) = (0, 0);
        for &c in &children {
            let result = match self.mem(c).done {
                1 => Status::Success,
                2 => Status::Failure,
                _ => self.exec(c),
            };
            match result {
                Status::Success => {
                    self.mem(c).done = 1;
                    succeeded += 1;
                }
                Status::Failure => {
                    self.mem(c).done = 2;
                    failed += 1;
                }
                Status::Running => {}
            }
        }
        let n = children.len();
        let outcome = match policy {
            ParallelPolicy::All if failed > 0 => Some(Status::Failure),
            ParallelPolicy::All if succeeded == n => Some(Status::Success),
            ParallelPolicy::One if succeeded > 0 => Some(Status::Success),
            ParallelPolicy::One if failed == n => Some(Status::Failure),
            _ => None,
        };
        match outcome {
            Some(status) => {
                for &c in &children {
                    self.abort(c, "the rest of its parallel ended");
                }
                self.finish(i);
                status
            }
            None => {
                self.mem(i).running = true;
                Status::Running
            }
        }
    }

    /// The best-scoring child, chosen on entry.
    fn utility(&mut self, i: u32, options: &[UtilityOption], selection: &Selection) -> Status {
        let children = self.children(i);
        let k = if self.mem(i).running {
            self.mem(i).cursor as usize
        } else {
            let current = self.mem(i).choice.map(|c| c as usize);
            let (host, bb) = (&*self.host, &*self.bb);
            let graph = |path: &str| host.score_graph(path, bb);
            let Some(choice) = choose(options, (bb, &graph), selection, current, self.rng) else {
                return Status::Failure;
            };
            let scores = options.iter().map(|o| score(o, bb, &graph)).collect();
            self.decide(i, choice.index as u32, "utility", scores);
            choice.index
        };
        self.run_chosen(i, children[k], k)
    }

    /// A child drawn by weight on entry.
    fn random(&mut self, i: u32, weights: &[f32]) -> Status {
        let children = self.children(i);
        let k = if self.mem(i).running {
            self.mem(i).cursor as usize
        } else {
            let total: f32 = weights.iter().sum();
            if total <= 0.0 {
                return Status::Failure;
            }
            let mut r = self.rng.next_f32() * total;
            let k = weights
                .iter()
                .position(|w| {
                    r -= w;
                    r < 0.0
                })
                .unwrap_or(weights.len() - 1);
            // A fresh draw is always a decision, even if it repeats the last.
            self.mem(i).choice = None;
            self.decide(i, k as u32, "random", Vec::new());
            k
        };
        self.run_chosen(i, children[k], k)
    }

    fn run_chosen(&mut self, i: u32, child: u32, k: usize) -> Status {
        let status = self.exec(child);
        let m = self.mem(i);
        m.running = status == Status::Running;
        m.cursor = k as u32;
        if status != Status::Running {
            self.finish(i);
        }
        status
    }

    /// Whether condition node `c` holds on the blackboard now.
    fn holds(&self, c: u32) -> bool {
        let NodeKind::Condition { key, op, value, .. } = &self.tree.nodes[c as usize].kind else {
            return false;
        };
        compare(self.bb.get(key), *op, value)
    }

    fn condition(&mut self, i: u32, abort: Abort) -> Status {
        let holds = self.holds(i);
        if self.mem(i).running {
            if abort == Abort::SelfOnly && !holds {
                self.abort(i + 1, "its condition no longer holds");
                self.finish(i);
                return Status::Failure;
            }
        } else if !holds {
            return Status::Failure;
        }
        let status = self.exec(i + 1);
        self.mem(i).running = status == Status::Running;
        status
    }

    /// Whether cooldown node `i` lets its child start.
    fn cooled(&self, i: u32) -> bool {
        self.state.time + EPS >= self.state.nodes[i as usize].until
    }

    fn cooldown(&mut self, i: u32, seconds: f32) -> Status {
        let now = self.state.time;
        // Waiting for a turn doesn't start the cooldown.
        if !self.mem(i).running && (!self.cooled(i) || self.turn_ready(i) == Some(false)) {
            return Status::Failure;
        }
        let status = self.exec(i + 1);
        let m = self.mem(i);
        m.running = status == Status::Running;
        if status != Status::Running {
            m.until = now + seconds;
        }
        status
    }

    fn repeat(&mut self, i: u32, count: u32) -> Status {
        match self.exec(i + 1) {
            Status::Running => {
                self.mem(i).running = true;
                Status::Running
            }
            Status::Failure => {
                self.finish(i);
                Status::Failure
            }
            Status::Success => {
                self.mem(i).count += 1;
                if count > 0 && self.mem(i).count >= count {
                    self.finish(i);
                    return Status::Success;
                }
                self.mem(i).running = true;
                Status::Running
            }
        }
    }

    fn time_limit(&mut self, i: u32, seconds: f32) -> Status {
        let now = self.state.time;
        if !self.mem(i).running {
            self.mem(i).start = now;
        } else if now - self.mem(i).start + EPS >= seconds {
            self.abort(i + 1, "its time was up");
            self.finish(i);
            return Status::Failure;
        }
        let status = self.exec(i + 1);
        self.mem(i).running = status == Status::Running;
        status
    }

    fn task(&mut self, i: u32, task: &TaskKind) -> Status {
        let now = self.state.time;
        let starting = !self.mem(i).running;
        if starting {
            self.mem(i).start = now;
            self.decisions.push(Decision {
                node: i,
                choice: 0,
                reason: "task".into(),
            });
        }
        let status = match task {
            TaskKind::Wait { seconds } => match now - self.mem(i).start + EPS >= *seconds {
                true => Status::Success,
                false => Status::Running,
            },
            TaskKind::SetBlackboard { key, value } => match self.bb.set(key, value.clone()) {
                Ok(()) => Status::Success,
                Err(_) => Status::Failure,
            },
            TaskKind::Succeed => Status::Success,
            TaskKind::Fail => Status::Failure,
            _ if starting => self.host.start(i, task, self.bb),
            _ => self.host.update(i, task, self.bb),
        };
        self.mem(i).running = status == Status::Running;
        match status {
            Status::Running if starting => self.host.log(Happened::Started(i)),
            Status::Running => {}
            ended => {
                let success = ended == Status::Success;
                self.host.log(Happened::Ended { node: i, success });
            }
        }
        status
    }
}

/// Tasks the tree runs itself.
fn builtin(task: &TaskKind) -> bool {
    matches!(
        task,
        TaskKind::Wait { .. } | TaskKind::SetBlackboard { .. } | TaskKind::Succeed | TaskKind::Fail
    )
}

/// `value_now op value` (unset compares only with `IsSet`/`NotSet`/`Eq None`/`Ne`).
fn compare(now: Option<&BbValue>, op: CmpOp, value: &BbValue) -> bool {
    let none = BbValue::None;
    let now = now.unwrap_or(&none);
    let numbers = || now.number().zip(value.number());
    match op {
        CmpOp::Eq => now == value,
        CmpOp::Ne => now != value,
        CmpOp::IsSet => *now != BbValue::None,
        CmpOp::NotSet => *now == BbValue::None,
        CmpOp::Lt => numbers().is_some_and(|(a, b)| a < b),
        CmpOp::Le => numbers().is_some_and(|(a, b)| a <= b),
        CmpOp::Gt => numbers().is_some_and(|(a, b)| a > b),
        CmpOp::Ge => numbers().is_some_and(|(a, b)| a >= b),
    }
}
