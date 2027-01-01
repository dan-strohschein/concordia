//! Input events for gameplay (M21 21.28): each tick's device events and action trigger events are
//! delivered to `InputListener`s in a fixed order (listeners before the UI, the UI, then gameplay
//! by priority), and a listener consumes what its rules say so later ones don't hear it. After
//! Enhanced Input (mapping-context priority, `bConsumeInput`) and UMG's routing (the UI handles
//! input before gameplay); Godot's `_input` / `_unhandled_input` and `set_input_as_handled`.

use concordia_core::id::EntityId;
use concordia_terra::World;

use crate::consumed::ConsumedActions;
use crate::event::InputEvent;
use crate::trigger::ActionEvent;

pub use concordia_script_protocol::input::{
    ConsumeRule, DeviceFilter, InputListener, InputMessage, ListenerStage,
};

impl ConsumedActions {
    /// Whether the UI took `message` this tick (the pointer, the keyboard, or a consumed action).
    pub fn takes(&self, message: &InputMessage) -> bool {
        match message {
            InputMessage::Action(a) => self.is_consumed(&a.action),
            m => {
                (self.pointer_consumed() && m.is_pointer()) || (self.keys_consumed() && m.is_key())
            }
        }
    }
}

/// The tick's messages: device events (with their actions) in order, then trigger events.
pub(crate) fn messages(
    map: &crate::map::InputMap,
    events: &[InputEvent],
    triggers: &[ActionEvent],
) -> Vec<InputMessage> {
    let devices = events.iter().map(|e| InputMessage::Device {
        actions: map.actions_reading(e),
        event: e.clone(),
    });
    devices
        .chain(triggers.iter().cloned().map(InputMessage::Action))
        .collect()
}

/// Delivers `messages` to every listener: `BeforeUi` ones by priority, then the UI's
/// consumption, then `Gameplay` ones by priority; each hears what is left and consumes by its rules.
pub(crate) fn deliver(world: &mut World, messages: &[InputMessage], ui: &ConsumedActions) {
    let mut order: Vec<(ListenerStage, std::cmp::Reverse<i32>, EntityId)> = world
        .sorted_with::<InputListener>()
        .into_iter()
        .filter_map(|id| {
            let l = world.get::<InputListener>(id)?;
            Some((l.stage, std::cmp::Reverse(l.priority), id))
        })
        .collect();
    order.sort();
    let mut taken = vec![false; messages.len()];
    let mut ui_done = false;
    for (stage, _, id) in order {
        if stage == ListenerStage::Gameplay && !ui_done {
            mark(&mut taken, messages, |m| ui.takes(m));
            ui_done = true;
        }
        if let Some(listener) = world.get_mut::<InputListener>(id) {
            listener.events = hear(listener, messages, &mut taken);
        }
    }
}

/// What `listener` hears of the messages not yet taken, marking what it consumes.
fn hear(
    listener: &InputListener,
    messages: &[InputMessage],
    taken: &mut [bool],
) -> Vec<InputMessage> {
    let mut heard = Vec::new();
    for (m, t) in messages.iter().zip(taken.iter_mut()) {
        if !*t && listener.hears(m) {
            heard.push(m.clone());
            *t = listener.consumes(m);
        }
    }
    heard
}

fn mark(taken: &mut [bool], messages: &[InputMessage], rule: impl Fn(&InputMessage) -> bool) {
    for (m, t) in messages.iter().zip(taken.iter_mut()) {
        *t |= rule(m);
    }
}
