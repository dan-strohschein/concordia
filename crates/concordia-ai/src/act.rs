//! Actions the game carries out (M23a 23a.1, ADR-0302): a brain asks for one by name with an `Act`
//! task, and waits for the game's answer.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Signal: an actor started an action; the game carries it out and answers with `ai.ActDone`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, name = "ai.ActStarted", category = "AI", default)]
pub struct AiActStarted {
    /// The action's number (it grows for each actor, so an old answer is never taken for a new one).
    pub act: u64,
    /// Its name: only the game knows what it means.
    pub action: String,
    /// Who it is aimed at, if the task named a key.
    pub target: Option<EntityId>,
}

/// Signal the game raises on the actor: its action ended.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, name = "ai.ActDone", category = "AI", default)]
pub struct AiActDone {
    /// The number from `ai.ActStarted`.
    pub act: u64,
    /// Whether it went well (the task succeeds or fails with it).
    pub success: bool,
}

/// Signal: an actor dropped an action before the game answered; the game should stop it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, name = "ai.ActAborted", category = "AI", default)]
pub struct AiActAborted {
    /// The number from `ai.ActStarted`.
    pub act: u64,
    /// Its name.
    pub action: String,
}

/// An action waiting for the game's answer.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.WaitingAct")]
pub struct WaitingAct {
    /// Its number.
    pub act: u64,
    /// The task node that asked.
    pub node: u32,
    /// Its name.
    pub action: String,
    /// The tick it started.
    pub started: u64,
}

/// The actions an actor is waiting for (added with its first `Act`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Acting", category = "AI", default)]
pub struct Acting {
    /// The number the last action got.
    pub last: u64,
    /// Actions without an answer yet.
    pub waiting: Vec<WaitingAct>,
}

impl Acting {
    /// Starts `action` for task `node`; its number.
    pub(crate) fn start(&mut self, node: u32, action: &str, tick: u64) -> u64 {
        self.last += 1;
        self.waiting.push(WaitingAct {
            act: self.last,
            node,
            action: action.to_owned(),
            started: tick,
        });
        self.last
    }

    /// The action task `node` waits for.
    pub(crate) fn of(&self, node: u32) -> Option<&WaitingAct> {
        self.waiting.iter().find(|w| w.node == node)
    }

    /// Ends and returns the action task `node` waits for.
    pub(crate) fn end(&mut self, node: u32) -> Option<WaitingAct> {
        let at = self.waiting.iter().position(|w| w.node == node)?;
        Some(self.waiting.remove(at))
    }
}
