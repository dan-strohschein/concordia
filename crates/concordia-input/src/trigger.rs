//! Action triggers and trigger events (M21 21.28), after Enhanced Input: each tick a trigger turns
//! an action's state into `None`, `Ongoing` or `Triggered`, and the change from last tick's
//! trigger state gives the events `Started`, `Ongoing`, `Triggered`, `Completed` and `Canceled`.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::map::InputMap;
use crate::value::{ActionState, ActionStates, ActionValue};

/// When an action triggers (Enhanced Input's `UInputTrigger*`); durations are in ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum Trigger {
    /// Every tick it is actuated (the implicit trigger).
    #[default]
    Down,
    /// Once, on the tick it is actuated.
    Pressed,
    /// Once, on the tick it is released (ongoing while held).
    Released,
    /// After it is held for `ticks` (ongoing until then); `one_shot` fires once per hold.
    Hold {
        /// Ticks to hold (at least 1).
        ticks: u32,
        /// Fire once per hold instead of every tick past the threshold.
        one_shot: bool,
    },
    /// On release, when held at most `ticks` (ongoing while held; canceled when held longer).
    Tap {
        /// The longest tap in ticks (at least 1).
        ticks: u32,
    },
}

impl Trigger {
    /// Whether this is the implicit trigger (left out of canonical text).
    pub fn is_down(&self) -> bool {
        *self == Self::Down
    }

    /// Whether its durations are at least one tick.
    pub fn is_valid(&self) -> bool {
        !matches!(self, Self::Hold { ticks: 0, .. } | Self::Tap { ticks: 0 })
    }

    /// The trigger state for `held` ticks of actuation so far (0: not actuated) and `state`.
    fn evaluate(self, state: &ActionState, held: u32, fired: bool) -> TriggerState {
        let actuated = state.pressed || state.just_pressed;
        match self {
            Self::Down => level(actuated, TriggerState::Triggered),
            Self::Pressed => level(state.just_pressed, TriggerState::Triggered),
            Self::Released if state.just_released || (state.just_pressed && !state.pressed) => {
                TriggerState::Triggered
            }
            Self::Released => level(state.pressed, TriggerState::Ongoing),
            Self::Hold { .. } if !actuated => TriggerState::None,
            Self::Hold { ticks, one_shot } => match (held >= ticks, one_shot && fired) {
                (true, true) => TriggerState::None,
                (true, false) => TriggerState::Triggered,
                (false, _) => TriggerState::Ongoing,
            },
            Self::Tap { ticks } => tap(state, held, ticks),
        }
    }
}

fn level(on: bool, state: TriggerState) -> TriggerState {
    if on { state } else { TriggerState::None }
}

/// A tap triggers on a release within `ticks` of holding, is ongoing until then, and gives up
/// once held longer.
fn tap(state: &ActionState, held: u32, ticks: u32) -> TriggerState {
    let released = state.just_released || (state.just_pressed && !state.pressed);
    match (state.pressed, released) {
        (false, true) if held <= ticks => TriggerState::Triggered,
        (true, _) if held <= ticks => TriggerState::Ongoing,
        _ => TriggerState::None,
    }
}

/// A trigger's state on one tick (Enhanced Input's `ETriggerState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TriggerState {
    #[default]
    None,
    Ongoing,
    Triggered,
}

/// What happened to an action this tick (Enhanced Input's `ETriggerEvent`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum TriggerEvent {
    /// Evaluation began (the first tick off `None`).
    Started,
    /// Still being evaluated (e.g. a hold below its threshold).
    Ongoing,
    /// The trigger fired.
    Triggered,
    /// It stopped after firing.
    Completed,
    /// It stopped without firing.
    Canceled,
}

/// The events for a change of trigger state, in order (Enhanced Input's transition table).
fn transition(from: TriggerState, to: TriggerState) -> &'static [TriggerEvent] {
    use TriggerEvent::{Canceled, Completed, Ongoing, Started, Triggered};
    use TriggerState as S;
    match (from, to) {
        (S::None, S::None) => &[],
        (S::None, S::Ongoing) => &[Started, Ongoing],
        (S::None, S::Triggered) => &[Started, Triggered],
        (S::Ongoing, S::None) => &[Canceled],
        (S::Ongoing, S::Ongoing) | (S::Triggered, S::Ongoing) => &[Ongoing],
        (S::Ongoing, S::Triggered) | (S::Triggered, S::Triggered) => &[Triggered],
        (S::Triggered, S::None) => &[Completed],
    }
}

/// One action's trigger event this tick, with the action's value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ActionEvent {
    /// The action.
    pub action: String,
    /// What happened.
    pub trigger: TriggerEvent,
    /// The action's value this tick.
    pub value: ActionValue,
}

/// Per-action trigger progress.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Progress {
    state: TriggerState,
    held: u32,
    fired: bool,
}

/// Steps every action's trigger once per tick; a play-world resource. It reads only action
/// states, so recorded states replay the same events.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActionTriggers {
    triggers: BTreeMap<String, Trigger>,
    progress: BTreeMap<String, Progress>,
    events: Vec<ActionEvent>,
}

impl ActionTriggers {
    /// Triggers for every action of `map`.
    pub fn new(map: &InputMap) -> Self {
        Self {
            triggers: map
                .actions
                .iter()
                .map(|(name, def)| (name.clone(), def.trigger))
                .collect(),
            ..Self::default()
        }
    }

    /// Advances one tick with its action states and returns its events (action-name order).
    pub fn step(&mut self, states: &ActionStates) -> &[ActionEvent] {
        self.events.clear();
        for (name, trigger) in &self.triggers {
            let Some(state) = states.get(name) else {
                continue;
            };
            let p = self.progress.entry(name.clone()).or_default();
            let actuated = state.pressed || state.just_pressed;
            // A release keeps the hold's length for this tick's evaluation (taps).
            if actuated {
                p.held = p.held.saturating_add(1);
            } else if !state.just_released {
                p.held = 0;
            }
            let next = trigger.evaluate(state, p.held, p.fired);
            p.fired = actuated && (p.fired || next == TriggerState::Triggered);
            for event in transition(p.state, next) {
                self.events.push(ActionEvent {
                    action: name.clone(),
                    trigger: *event,
                    value: state.value,
                });
            }
            p.state = next;
            if !state.pressed {
                p.held = 0;
            }
        }
        &self.events
    }

    /// The events of the last stepped tick.
    pub fn events(&self) -> &[ActionEvent] {
        &self.events
    }
}
