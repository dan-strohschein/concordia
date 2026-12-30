//! Predicted actions (M22 22.3b, ADR-0462): an attack, a dash, a use. The owner's client raises a
//! [`StartAction`] under a key; a predicted system decides, on the client at once and on the server
//! for good, whether it starts, and says so with [`PredictedActions::start`]. An action the client
//! started and the server didn't is rejected: its effects are rolled back and the client's other
//! systems get an [`ActionRejected`].

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The input of a predicted action: starts `action` on the target, which its raiser must own.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(rpc(server, predicted), category = "Networking", default)]
#[serde(default, deny_unknown_fields)]
pub struct StartAction {
    /// Which action, in the game's own words.
    pub action: String,
    /// Its key: [`PredictedActions::next_key`].
    pub key: u32,
    /// Where it is aimed, as the action takes it (zero: nowhere).
    pub aim: Vec3,
}

/// The actions an entity started, by key: the server's list settles what its owner predicted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Networking", default)]
#[serde(default, deny_unknown_fields)]
pub struct PredictedActions {
    /// The newest key started (0: none yet).
    #[reflect(replicated(owner_only))]
    pub newest: u32,
    /// Which of the [`REMEMBERED_KEYS`] keys before `newest` started, the nearest in the lowest bit.
    #[reflect(replicated(owner_only))]
    pub earlier: u32,
}

/// How many keys before the newest are remembered.
pub const REMEMBERED_KEYS: u32 = u32::BITS;

impl PredictedActions {
    /// The key for the next action.
    pub fn next_key(&self) -> u32 {
        self.newest.saturating_add(1)
    }

    /// Notes that the action under `key` starts. False, and it must not start, for key 0, a key
    /// already started, or one too old to tell.
    pub fn start(&mut self, key: u32) -> bool {
        if key > self.newest {
            let ahead = key - self.newest;
            // The old newest becomes the bit `ahead` below the new one.
            let mark = if self.newest == 0 { 0 } else { 1 };
            self.earlier = self.earlier.checked_shl(ahead).unwrap_or(0)
                | u32::checked_shl(mark, ahead - 1).unwrap_or(0);
            self.newest = key;
            return true;
        }
        match self.bit(key) {
            Some(bit) if self.earlier & bit == 0 => {
                self.earlier |= bit;
                true
            }
            _ => false,
        }
    }

    /// Whether the action under `key` started (false for one too old to tell).
    pub fn has_started(&self, key: u32) -> bool {
        key != 0 && (key == self.newest || self.bit(key).is_some_and(|bit| self.earlier & bit != 0))
    }

    /// `key`'s place in `earlier`.
    fn bit(&self, key: u32) -> Option<u32> {
        let behind = self.newest.checked_sub(key)?;
        let place = behind.checked_sub(1).filter(|_| key != 0)?;
        1u32.checked_shl(place)
    }
}

/// Signal, on the owner's client: the server didn't start an action this client had started. Its
/// predicted state and the cues it played are already undone; stop what else it began.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Networking", default)]
#[serde(default, deny_unknown_fields)]
pub struct ActionRejected {
    /// The action.
    pub action: String,
    /// Its key.
    pub key: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_starts_once_in_any_order() {
        let mut actions = PredictedActions::default();
        assert!(!actions.start(0) && !actions.has_started(0));
        assert_eq!(actions.next_key(), 1);
        for key in [1, 4, 3, 35] {
            assert!(actions.start(key), "{key}");
            assert!(actions.has_started(key) && !actions.start(key), "{key}");
        }
        assert!(actions.has_started(4) && actions.has_started(3));
        assert!(
            !actions.has_started(2) && !actions.has_started(1),
            "never; too old"
        );
        assert!(actions.start(5), "late but in reach");
        assert!(!actions.start(2), "too old to tell");
        assert!(actions.start(u32::MAX) && !actions.has_started(35));
        assert_eq!(actions.next_key(), u32::MAX);
        assert!(!actions.start(actions.next_key()));
    }
}
