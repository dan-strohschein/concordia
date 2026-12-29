//! Moves any actor may use (M23a 23a.4): circling, keeping a distance, dodging, fleeing, patrolling,
//! wandering, investigating and staying near. Each picks goals for navigation to walk to.

use concordia_core::id::EntityId;
use concordia_core::math::{Vec3, portable};
use concordia_core::rng::{SimRng, processor_seed};
use concordia_nav::sideways;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::danger::width;
use crate::engine::{EngineHost, stream};
use crate::facing::yaw_of;
use crate::query::{Level, on_circle};
use crate::{BbValue, Blackboard, BtState, Pace, Status, TaskKind};

/// How far apart fleeing looks for its next goal, in metres.
const FLEE_STEP: f32 = 6.0;

/// A flight must gain at least this much distance, in metres, or the actor is cornered.
const FLEE_GAIN: f32 = 1.0;

/// How far to each side an investigator looks, in degrees.
const LOOK_AROUND: f32 = 80.0;

/// The order a route's points are walked in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.RouteOrder")]
pub enum RouteOrder {
    /// Round and round.
    #[default]
    Loop,
    /// To the end and back again.
    BackAndForth,
    /// To the end; then the patrol succeeds.
    Once,
}

/// Points to patrol, in world space.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Route", category = "AI", default)]
#[serde(default)]
pub struct Route {
    /// The points.
    pub points: Vec<[f32; 3]>,
    /// Their order.
    pub order: RouteOrder,
    /// Seconds to wait at each.
    pub wait_seconds: f32,
}

impl Route {
    /// The point of leg `leg` (none: the route is done).
    fn point(&self, leg: u32) -> Option<Vec3> {
        let (n, leg) = (self.points.len(), leg as usize);
        let at = match self.order {
            _ if n == 0 => return None,
            RouteOrder::Once => leg,
            RouteOrder::Loop => leg % n,
            RouteOrder::BackAndForth => {
                let period = (2 * (n - 1)).max(1);
                let k = leg % period;
                k.min(period - k)
            }
        };
        self.points.get(at).copied().map(Vec3::from_array)
    }
}

/// A move under way.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Step")]
pub struct Step {
    /// The task node.
    pub node: u32,
    /// Where it walks to now.
    pub goal: Option<[f32; 3]>,
    /// Its part: a patrol's leg, or 1 once an investigator looks around.
    pub leg: u32,
    /// It waits at its goal.
    pub waiting: bool,
    /// The tick it, or its wait, began.
    pub since: u64,
    /// The way it faced when it began to look around, in radians.
    pub yaw: f32,
    /// What it watches as it moves.
    pub look: Option<[f32; 3]>,
    /// The task turns the actor itself.
    pub turns_itself: bool,
}

/// An actor's moves under way (added with its first).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Moving", category = "AI", default)]
pub struct Moving {
    /// The moves.
    pub steps: Vec<Step>,
}

impl Moving {
    /// Notes how a move stands.
    pub(crate) fn note(&mut self, step: Step) {
        self.steps.retain(|s| s.node != step.node);
        self.steps.push(step);
    }

    /// Forgets moves that no longer run.
    pub(crate) fn settle(&mut self, state: &BtState) {
        self.steps
            .retain(|s| state.nodes.get(s.node as usize).is_some_and(|n| n.running));
    }
}

/// Whether `task` is one of this module's.
pub(crate) fn is_move(task: &TaskKind) -> bool {
    matches!(
        task,
        TaskKind::Strafe { .. }
            | TaskKind::KeepDistance { .. }
            | TaskKind::Dodge
            | TaskKind::Flee { .. }
            | TaskKind::Patrol { .. }
            | TaskKind::Wander { .. }
            | TaskKind::Investigate { .. }
            | TaskKind::StayNear { .. }
    )
}

impl EngineHost<'_> {
    /// Starts or continues a move. When it ends, the actor stops.
    pub(crate) fn run_move(
        &mut self,
        node: u32,
        task: &TaskKind,
        bb: &Blackboard,
        starting: bool,
    ) -> Status {
        let tick = self.shared.tick;
        let fresh = Step {
            node,
            since: tick,
            ..Step::default()
        };
        let known = self.moving.steps.iter().find(|s| s.node == node);
        let mut step = known.copied().filter(|_| !starting).unwrap_or(fresh);
        let status = match (self.own.is_some(), self.nav.is_some()) {
            (true, true) if starting || !self.path_failed() => {
                self.advance(&mut step, task, bb).unwrap_or(Status::Failure)
            }
            _ => Status::Failure,
        };
        match status {
            Status::Running => self.moving.note(step),
            _ => self.halt(),
        }
        if status == Status::Failure {
            return self.fail("it can't move there, or has nothing to move for");
        }
        status
    }

    /// None: it can't go on.
    fn advance(&mut self, step: &mut Step, task: &TaskKind, bb: &Blackboard) -> Option<Status> {
        match task {
            TaskKind::Strafe {
                key,
                radius,
                clockwise,
                seconds,
            } => {
                let center = self.believed_point(bb, key)?;
                self.strafe(step, center, *radius, *clockwise, *seconds)
            }
            TaskKind::KeepDistance { key, min, max } => {
                let from = self.believed_point(bb, key)?;
                self.keep_distance(step, from, *min, *max)
            }
            TaskKind::Dodge => self.dodge(step),
            TaskKind::Flee { key, distance } => {
                let threat = self.believed_point(bb, key)?;
                self.flee(step, threat, *distance)
            }
            TaskKind::Patrol { route_key } => self.patrol(step, route_key, bb),
            TaskKind::Wander { radius, around_key } => {
                let around = match around_key.is_empty() {
                    true => self.at(),
                    false => self.believed_point(bb, around_key)?,
                };
                self.wander(step, around, *radius)
            }
            TaskKind::Investigate { key, seconds } => self.investigate(step, key, *seconds, bb),
            TaskKind::StayNear { key, distance } => {
                let whom = self.believed_point(bb, key)?;
                self.stay_near(step, whom, *distance)
            }
            _ => None,
        }
    }

    /// Circles `center`, watching it.
    fn strafe(
        &mut self,
        step: &mut Step,
        center: Vec3,
        radius: f32,
        clockwise: bool,
        seconds: f32,
    ) -> Option<Status> {
        if seconds > 0.0 && self.seconds_since(step) >= seconds {
            return Some(Status::Success);
        }
        step.look = Some(center.to_array());
        let off_circle = |g: Vec3| (sideways(g, center) - radius).abs() > 0.5;
        if self.needs_goal(step, off_circle) {
            let stride = 1.5f32.max(2.0 * self.tolerance());
            let lead = (stride / radius).clamp(0.2, std::f32::consts::FRAC_PI_2);
            let lead = if clockwise { -lead } else { lead };
            let next = on_circle(center, radius, angle_from(center, self.at()) + lead);
            step.goal = Some(self.reach(next)?.to_array());
        }
        self.walk_on(step, Pace::Walk)
    }

    /// Steps back from, or up to, `from`, watching it.
    fn keep_distance(&mut self, step: &mut Step, from: Vec3, min: f32, max: f32) -> Option<Status> {
        let slack = match self.reached(step) {
            true => self.tolerance(),
            false => 0.0,
        };
        let within = |d: f32, slack: f32| d >= min - slack && d <= max + slack;
        if within(sideways(self.at(), from), slack) {
            return Some(Status::Success);
        }
        step.look = Some(from.to_array());
        if self.needs_goal(step, |g| !within(sideways(g, from), 0.25)) {
            let straight = angle_from(from, self.at());
            let middle = (min + max) / 2.0;
            let turns = [0.0f32, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0];
            let next = turns.iter().find_map(|a| {
                self.reach_directly(on_circle(from, middle, straight + a.to_radians()))
            })?;
            step.goal = Some(next.to_array());
        }
        self.walk_on(step, Pace::Run)
    }

    /// Leaves every danger it has noticed, by the shortest way that isn't into another.
    fn dodge(&mut self, step: &mut Step) -> Option<Status> {
        let shared = self.shared;
        let alarms = shared.alarms.get(&self.id)?;
        let known: Vec<EntityId> = alarms.noticed(shared.tick).collect();
        let areas = || known.iter().filter_map(|id| shared.dangers.get(id));
        let edge = width(self.nav.as_ref());
        let in_any = |p: Vec3, margin: f32| areas().any(|(d, t)| d.holds(t, p, margin));
        if !in_any(self.at(), edge) {
            // Nothing to dodge fails; having got out succeeds.
            return step.goal.map(|_| Status::Success);
        }
        if self.needs_goal(step, |g| in_any(g, edge)) {
            let margin = edge + self.tolerance() + 0.05;
            let exits = areas().flat_map(|(d, t)| d.exits(t, self.at(), margin));
            let mut exits: Vec<Vec3> = exits.collect();
            exits.sort_by(|a, b| sideways(*a, self.at()).total_cmp(&sideways(*b, self.at())));
            let next = exits
                .into_iter()
                .filter_map(|e| self.reach_directly(e))
                .find(|e| !in_any(*e, edge))?;
            step.goal = Some(next.to_array());
        }
        self.walk_on(step, Pace::Run)
    }

    /// Runs from `threat` until `distance` away. Cornered, it fails.
    fn flee(&mut self, step: &mut Step, threat: Vec3, distance: f32) -> Option<Status> {
        let now = sideways(self.at(), threat);
        if now >= distance {
            return Some(Status::Success);
        }
        if self.needs_goal(step, |g| sideways(g, threat) < now + FLEE_GAIN / 2.0) {
            let away = angle_from(threat, self.at());
            let stride = FLEE_STEP.max(3.0 * self.tolerance());
            let next = (0..16)
                .filter_map(|k| {
                    let angle = away + std::f32::consts::TAU * k as f32 / 16.0;
                    self.reach_directly(on_circle(self.at(), stride, angle))
                        .or_else(|| self.reach_directly(on_circle(self.at(), stride / 2.0, angle)))
                })
                .filter(|p| sideways(*p, threat) >= now + FLEE_GAIN)
                .reduce(
                    |best, p| match sideways(p, threat) > sideways(best, threat) + 1e-3 {
                        true => p,
                        false => best,
                    },
                )?;
            step.goal = Some(next.to_array());
        }
        self.walk_on(step, Pace::Run)
    }

    /// Walks a route from its nearest point on.
    fn patrol(&mut self, step: &mut Step, route_key: &str, bb: &Blackboard) -> Option<Status> {
        let on = match (route_key.is_empty(), bb.get(route_key)) {
            (true, _) => self.id,
            (false, Some(BbValue::Entity(e))) => *e,
            _ => return None,
        };
        let shared = self.shared;
        let route = shared.routes.get(&on)?;
        if step.goal.is_none() {
            let from = self.at();
            let far = |p: &[f32; 3]| sideways(Vec3::from_array(*p), from);
            let points = route.points.iter().enumerate();
            let nearest = points.min_by(|a, b| far(a.1).total_cmp(&far(b.1)))?;
            step.leg = nearest.0 as u32;
        } else if !step.waiting && self.reached(step) {
            step.waiting = true;
            step.since = shared.tick;
        }
        if step.waiting && self.seconds_since(step) >= route.wait_seconds {
            step.waiting = false;
            step.leg += 1;
        }
        let Some(next) = route.point(step.leg) else {
            return Some(Status::Success);
        };
        step.goal = Some(next.to_array());
        self.walk_on(step, Pace::Walk)
    }

    /// Walks to a random point within `radius` of `around`.
    fn wander(&mut self, step: &mut Step, around: Vec3, radius: f32) -> Option<Status> {
        if step.goal.is_some() && self.reached(step) {
            return Some(Status::Success);
        }
        if step.goal.is_none() {
            let next = self.random_point(around, radius, "ai.wander")?;
            step.goal = Some(next.to_array());
        }
        self.walk_on(step, Pace::Walk)
    }

    /// Goes to where a key's target was when it began, then looks left, right and ahead.
    fn investigate(
        &mut self,
        step: &mut Step,
        key: &str,
        seconds: f32,
        bb: &Blackboard,
    ) -> Option<Status> {
        if step.goal.is_none() {
            step.goal = Some(self.believed_point(bb, key)?.to_array());
        }
        if step.leg == 0 {
            if !self.reached(step) {
                return self.walk_on(step, Pace::Walk);
            }
            self.halt();
            step.leg = 1;
            step.since = self.shared.tick;
            step.yaw = self.own.map_or(0.0, yaw_of);
        }
        let share = self.seconds_since(step) / seconds.max(1e-3);
        let side = match share {
            s if s >= 1.0 => return Some(Status::Success),
            s if s < 1.0 / 3.0 => LOOK_AROUND,
            s if s < 2.0 / 3.0 => -LOOK_AROUND,
            _ => 0.0,
        };
        let look = on_circle(self.at(), 5.0, step.yaw + side.to_radians());
        step.look = Some(look.to_array());
        Some(Status::Running)
    }

    /// Follows `whom` when more than `distance` away, and never ends by itself.
    fn stay_near(&mut self, step: &mut Step, whom: Vec3, distance: f32) -> Option<Status> {
        let far = sideways(self.at(), whom);
        let following = step.goal.is_some();
        // Once it sets off it comes well inside, so it doesn't stop and start.
        if far <= distance * if following { 0.7 } else { 1.0 } {
            if following {
                self.halt();
                step.goal = None;
            }
            return Some(Status::Running);
        }
        let moved = |g: Vec3| sideways(g, whom) > (distance * 0.3).min(1.0);
        if self.needs_goal(step, moved) {
            step.goal = Some(whom.to_array());
        }
        let pace = match far > 2.0 * distance {
            true => Pace::Run,
            false => Pace::Walk,
        };
        self.walk_on(step, pace)
    }
}

/// What the moves share.
impl EngineHost<'_> {
    /// Where the actor is (callers have checked that it is somewhere).
    fn at(&self) -> Vec3 {
        self.own.map_or(Vec3::ZERO, |t| t.translation)
    }

    /// How close to its goal navigation stops.
    fn tolerance(&self) -> f32 {
        self.nav.as_ref().map_or(0.0, |n| n.target_desired_distance)
    }

    fn seconds_since(&self, step: &Step) -> f32 {
        self.shared.tick.saturating_sub(step.since) as f32 * self.shared.dt + 1e-4
    }

    /// Whether it is at its goal, or as close as it can get.
    fn reached(&self, step: &Step) -> bool {
        step.goal
            .is_some_and(|g| self.already_at(Vec3::from_array(g)) || self.arrival().is_some())
    }

    /// Whether it needs another goal: it has none, is there, or `stale` says so.
    fn needs_goal(&self, step: &Step, stale: impl Fn(Vec3) -> bool) -> bool {
        self.reached(step) || step.goal.is_none_or(|g| stale(Vec3::from_array(g)))
    }

    fn walk_on(&mut self, step: &Step, pace: Pace) -> Option<Status> {
        let goal = Vec3::from_array(step.goal?);
        self.set_pace(pace);
        let aimed = self.nav.as_ref().and_then(|n| n.target) == Some(goal);
        (aimed && !self.pace_changed || self.set_nav_target(Some(goal))).then_some(Status::Running)
    }

    /// Stops walking.
    pub(crate) fn halt(&mut self) {
        if self.nav.as_ref().is_some_and(|n| n.target.is_some()) {
            self.set_nav_target(None);
        }
    }

    /// A random point it can walk to within `radius` of `around`, drawn from random stream `name`.
    pub(crate) fn random_point(&self, around: Vec3, radius: f32, name: &str) -> Option<Vec3> {
        let seed = processor_seed(self.shared.seed, self.shared.tick, name);
        let mut rng = SimRng::new(seed).fork(stream(self.id));
        (0..8).find_map(|_| {
            let angle = std::f32::consts::TAU * rng.next_f32();
            let far = radius * rng.next_f32().sqrt();
            self.reach(on_circle(around, far, angle))
        })
    }

    fn level(&self) -> Level<'_> {
        Level::around(self.at(), self.nav.as_ref(), &self.shared.meshes, None)
    }

    /// `point` on the navmesh, if the actor can walk there.
    fn reach(&self, point: Vec3) -> Option<Vec3> {
        self.level().reach(self.at(), point)
    }

    /// [`Self::reach`], only if the way there is no great detour.
    fn reach_directly(&self, point: Vec3) -> Option<Vec3> {
        let level = self.level();
        let there = level.reach(self.at(), point)?;
        let Some(mesh) = level.mesh else {
            return Some(there);
        };
        let path = mesh.path(self.at(), there).ok()?;
        let straight = sideways(self.at(), there);
        (!path.partial && path.length <= 1.5 * straight + 0.5).then_some(there)
    }
}

/// The angle of `p` seen from `center` (0: +Z, turning toward +X).
fn angle_from(center: Vec3, p: Vec3) -> f32 {
    portable::atan2f(p.x - center.x, p.z - center.z)
}
