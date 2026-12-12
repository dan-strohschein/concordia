//! Action values and per-tick action state.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

pub use concordia_script_protocol::input::{ActionState, ActionValue};

/// Every action's state, by name; a play-world resource updated once per tick.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct ActionStates {
    /// States by action name.
    pub actions: BTreeMap<String, ActionState>,
}

impl ActionStates {
    /// An action's state.
    pub fn get(&self, action: &str) -> Option<&ActionState> {
        self.actions.get(action)
    }

    /// The actions whose state differs from `earlier` (new actions included), with their state now.
    pub fn changed_since(&self, earlier: &ActionStates) -> BTreeMap<String, ActionState> {
        self.actions
            .iter()
            .filter(|(name, state)| earlier.actions.get(*name) != Some(state))
            .map(|(name, state)| (name.clone(), *state))
            .collect()
    }

    /// The tick's values as an [`InputFrame`] (action ids are sorted-name indices).
    pub fn frame(&self) -> InputFrame {
        InputFrame(
            self.actions
                .values()
                .enumerate()
                .map(|(id, state)| (id as u32, state.value))
                .collect(),
        )
    }
}

/// One tick's post-mapping input, sorted by action id; what M3 replays record.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct InputFrame(pub Vec<(u32, ActionValue)>);
