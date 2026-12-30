//! Choosing among an actor's actions (M23a 23a.6, ADR-0303). `UseAction` draws one by weight from
//! those possible now: on, off cooldown, in range (or near enough to walk there), with its turn.
//! The actor keeps its choice until it used it or it is possible no more.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::rng::{SimRng, processor_seed};
use concordia_nav::sideways;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::engine::{EngineHost, stream};
use crate::turns::Turn;
use crate::{Action, BbValue, Blackboard, Pace, Status};

/// The action a `UseAction` node chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Picked")]
pub struct Picked {
    /// The node.
    pub node: u32,
    /// The action.
    pub action: String,
}

/// An actor's choices and cooldowns (added with its first).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Using", category = "AI", default)]
pub struct Using {
    /// What each node chose and hasn't finished.
    pub picked: Vec<Picked>,
    /// The tick each action is possible again.
    pub ready_at: BTreeMap<String, u64>,
}

impl Using {
    fn of(&self, node: u32) -> Option<&str> {
        let picked = self.picked.iter().find(|p| p.node == node)?;
        Some(&picked.action)
    }

    fn forget(&mut self, node: u32) {
        self.picked.retain(|p| p.node != node);
    }
}

/// What a `UseAction` node asks for.
#[derive(Debug, Clone, Copy)]
pub struct WantedAction<'a> {
    /// The `Entity` key holding its target.
    pub target_key: &'a str,
    /// Metres it may walk to get in range.
    pub approach: f32,
}

impl EngineHost<'_> {
    /// The actor's listed action `name`.
    fn listed(&self, name: &str) -> Option<&Action> {
        self.shared.actions.get(&self.id)?.by_name.get(name)
    }

    /// Whether the actor's list lets it do `name` now. What isn't listed is the brain's business.
    pub(crate) fn allows(&self, name: &str) -> bool {
        self.listed(name)
            .is_none_or(|a| a.enabled && !self.cooling(name))
    }

    fn cooling(&self, name: &str) -> bool {
        let ready_at = self.using.ready_at.get(name);
        ready_at.is_some_and(|ready| self.shared.tick < *ready)
    }

    /// Starts `name`'s cooldown: it ended, one way or another.
    pub(crate) fn cool(&mut self, name: &str) {
        let tick = self.shared.tick;
        let seconds = self.listed(name).map_or(0.0, |a| a.cooldown);
        self.using.ready_at.retain(|_, ready| tick < *ready);
        if seconds > 0.0 {
            let ticks = (seconds / self.shared.dt).round() as u64;
            self.using.ready_at.insert(name.to_owned(), tick + ticks);
        }
    }

    /// The target, and how far away the actor believes it is, unless it may not act on it.
    fn prey(&self, key: &str, bb: &Blackboard) -> Option<(EntityId, f32)> {
        let Some(BbValue::Entity(whom)) = bb.get(key) else {
            return None;
        };
        if self.lost(*whom) || self.rests_from(*whom) {
            return None;
        }
        let there = self.believed_point(bb, key)?;
        Some((*whom, sideways(self.own?.translation, there)))
    }

    /// Whether node `node` has an action it can start now. If only its turn is missing, asks for it.
    pub(crate) fn ready(&mut self, node: u32, wanted: WantedAction<'_>, bb: &Blackboard) -> bool {
        let Some((whom, distance)) = self.prey(wanted.target_key, bb) else {
            self.using.forget(node);
            return false;
        };
        let possible = |name: &str, a: &Action| {
            let in_reach = distance >= a.min_range && distance <= a.max_range + wanted.approach;
            in_reach && a.weight > 0.0 && a.enabled && !self.cooling(name)
        };
        let kept = self.using.of(node).filter(|name| {
            let action = self.listed(name);
            action.is_some_and(|a| possible(name, a))
        });
        let choice = kept.map(str::to_owned).or_else(|| {
            let actions = self.shared.actions.get(&self.id)?;
            let all = actions.by_name.iter();
            let able: Vec<_> = all.filter(|(name, a)| possible(name, a)).collect();
            self.draw(&able)
        });
        self.using.forget(node);
        let Some(action) = choice else {
            return false;
        };
        let turn = self.listed(&action).and_then(|a| a.turn.clone());
        self.using.picked.push(Picked { node, action });
        turn.is_none_or(|t| {
            let turn = Turn {
                node,
                on: whom,
                pool: t.pool,
                cost: t.cost,
                since: self.shared.tick,
            };
            self.turns.take(&mut self.asked, turn)
        })
    }

    /// Draws one by weight.
    fn draw(&self, able: &[(&String, &Action)]) -> Option<String> {
        let total: f32 = able.iter().map(|(_, a)| a.weight).sum();
        let seed = processor_seed(self.shared.seed, self.shared.tick, "ai.choose");
        let mut left = SimRng::new(seed).fork(stream(self.id)).next_f32() * total;
        let drawn = able.iter().find(|(_, a)| {
            left -= a.weight;
            left < 0.0
        });
        drawn.or(able.last()).map(|(name, _)| (*name).clone())
    }

    pub(crate) fn start_use(
        &mut self,
        node: u32,
        wanted: WantedAction<'_>,
        bb: &Blackboard,
    ) -> Status {
        if !self.ready(node, wanted, bb) {
            let waits = self.using.of(node).is_some();
            return self.fail(match waits {
                true => "it waits for its turn",
                false => "no action is possible now",
            });
        }
        self.close_in(node, wanted, bb)
    }

    pub(crate) fn go_on_using(
        &mut self,
        node: u32,
        wanted: WantedAction<'_>,
        limit_seconds: f32,
        bb: &Blackboard,
    ) -> Status {
        let name = self.using.of(node).map(str::to_owned);
        let needs_turn = name
            .and_then(|n| self.listed(&n))
            .is_some_and(|a| a.turn.is_some());
        if needs_turn && !self.turns.holds(node) {
            self.drop_use(node);
            return self.fail("its turn was taken back");
        }
        if self.acting.of(node).is_none() {
            return self.close_in(node, wanted, bb);
        }
        let status = self.await_act(node, limit_seconds);
        if status != Status::Running {
            self.using.forget(node);
        }
        status
    }

    /// Starts the chosen action if its target is in range, or walks closer.
    fn close_in(&mut self, node: u32, wanted: WantedAction<'_>, bb: &Blackboard) -> Status {
        let key = wanted.target_key;
        let action = self.using.of(node).map(str::to_owned);
        let (Some(name), Some((_, distance))) = (action, self.prey(key, bb)) else {
            self.drop_use(node);
            return self.fail("it lost its target");
        };
        let range = self
            .listed(&name)
            .filter(|a| a.enabled)
            .map(|a| (a.min_range, a.max_range));
        let status = match range {
            Some((min, max)) if distance >= min && distance <= max => {
                self.halt();
                return self.start_act(node, &name, key, bb);
            }
            Some((min, max)) if distance >= min && distance <= max + wanted.approach => {
                self.set_pace(Pace::Run);
                self.follow(bb, key)
            }
            _ => Status::Failure,
        };
        match status {
            Status::Running => Status::Running,
            // It stands as close as it gets, yet out of range.
            _ => {
                self.drop_use(node);
                self.fail("it can't get in range")
            }
        }
    }

    /// Drops what node `node` was doing.
    pub(crate) fn drop_use(&mut self, node: u32) {
        self.using.forget(node);
        self.drop_act(node);
        self.halt();
    }
}
