//! `InputActions` (M2 phase 2.10a): watched actions mirrored into a component every tick, so
//! gameplay scripts (which see only components) can read input.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_terra::{FnSystem, SystemCtx, World, system};

use crate::consumed::ConsumedActions;
use crate::devices::InputDevices;
use crate::event::DeviceEvents;
use crate::listener::{deliver, messages};
use crate::sampler::InputSampler;
use crate::screen::{ScreenView, ViewLens};
use crate::trigger::ActionTriggers;
use crate::value::{ActionState, ActionStates, ActionValue};

pub use concordia_script_protocol::input::{InputActions, InputButton};

/// The name of the system that fills [`InputActions`].
pub const ACTIONS: &str = "input.actions";

/// One action's mirrored state, from last tick's mirror, this tick's raw state and consumption.
pub fn mirror_action(
    previous: Option<&ActionState>,
    raw: &ActionState,
    consumed: bool,
) -> ActionState {
    let was = previous.is_some_and(|p| p.pressed);
    if consumed {
        return ActionState {
            pressed: false,
            just_pressed: false,
            just_released: was,
            value: ActionValue::zero(raw.value.kind()),
        };
    }
    let tap = raw.just_pressed && !raw.pressed;
    ActionState {
        pressed: raw.pressed,
        just_pressed: raw.just_pressed || (raw.pressed && !was),
        just_released: (was && !raw.pressed) || tap,
        value: raw.value,
    }
}

/// `input.actions` in `PrePhysics`: after sampling and the UI's consumption, before click-to-move;
/// it mirrors actions, devices and the view, and delivers input events to listeners.
pub(crate) fn actions_system(
    lens: Option<ViewLens>,
) -> FnSystem<impl FnMut(&mut World, &SystemCtx<'_>) + Send> {
    system(ACTIONS, move |world: &mut World, _: &SystemCtx<'_>| {
        mirror_all(world);
        publish_devices(world, lens.as_ref());
        deliver_events(world);
    })
    .after_if_present("input.sample")
    .after_if_present("ui.interact")
    .before_if_present("nav.click")
}

/// Every `InputDevices` and `ScreenView` gets this tick's device state and view.
fn publish_devices(world: &mut World, lens: Option<&ViewLens>) {
    let Some(devices) = world
        .resource::<InputSampler>()
        .map(|s| crate::devices::devices_state(s.devices()))
    else {
        return;
    };
    let ids = world.entity_ids_sorted();
    if ids.iter().any(|id| world.get::<ScreenView>(*id).is_some()) {
        let view = crate::screen::seen(world, lens, devices.viewport, devices.pointer);
        for id in &ids {
            if let Some(v) = world.get_mut::<ScreenView>(*id) {
                *v = view.clone();
            }
        }
    }
    for id in ids {
        if let Some(d) = world.get_mut::<InputDevices>(id) {
            *d = devices.clone();
        }
    }
}

/// Delivers the tick's device and trigger events to every `InputListener`.
fn deliver_events(world: &mut World) {
    let (Some(sampler), Some(events), Some(triggers)) = (
        world.resource::<InputSampler>(),
        world.resource::<DeviceEvents>(),
        world.resource::<ActionTriggers>(),
    ) else {
        return;
    };
    let messages = messages(sampler.map(), &events.0, triggers.events());
    let consumed = world
        .resource::<ConsumedActions>()
        .cloned()
        .unwrap_or_default();
    deliver(world, &messages, &consumed);
}

fn mirror_all(world: &mut World) {
    let Some(states) = world.resource::<ActionStates>().cloned() else {
        return;
    };
    let consumed = world
        .resource::<ConsumedActions>()
        .cloned()
        .unwrap_or_default();
    let ids: Vec<EntityId> = world
        .entity_ids_sorted()
        .into_iter()
        .filter(|id| world.get::<InputActions>(*id).is_some())
        .collect();
    for id in ids {
        if let Some(actions) = world.get_mut::<InputActions>(id) {
            actions.states = mirrored(actions, &states, &consumed);
        }
    }
    mirror_buttons(world, &states, &consumed);
}

/// Every `InputButton`'s action, by the same rules as `InputActions`.
fn mirror_buttons(world: &mut World, states: &ActionStates, consumed: &ConsumedActions) {
    let ids: Vec<EntityId> = world
        .entity_ids_sorted()
        .into_iter()
        .filter(|id| world.get::<InputButton>(*id).is_some())
        .collect();
    for id in ids {
        if let Some(button) = world.get_mut::<InputButton>(id) {
            let next = states.get(&button.action).map(|raw| {
                let was = ActionState {
                    pressed: button.pressed,
                    just_pressed: button.just_pressed,
                    just_released: button.just_released,
                    value: ActionValue::Button(button.pressed),
                };
                mirror_action(Some(&was), raw, consumed.is_consumed(&button.action))
            });
            let next = next.unwrap_or(ActionState {
                pressed: false,
                just_pressed: false,
                just_released: false,
                value: ActionValue::Button(false),
            });
            (button.pressed, button.just_pressed, button.just_released) =
                (next.pressed, next.just_pressed, next.just_released);
        }
    }
}

fn mirrored(
    actions: &InputActions,
    states: &ActionStates,
    consumed: &ConsumedActions,
) -> BTreeMap<String, ActionState> {
    actions
        .watch
        .iter()
        .filter_map(|name| {
            let raw = states.get(name)?;
            let next = mirror_action(actions.states.get(name), raw, consumed.is_consumed(name));
            Some((name.clone(), next))
        })
        .collect()
}
