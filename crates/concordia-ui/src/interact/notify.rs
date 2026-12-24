//! Node-level pointer and visibility signals (M21 21.91, ADR-0526): hover enter/leave along the
//! hit path (Unreal's `OnMouseEnter`/`OnMouseLeave`, Godot's `mouse_entered`/`mouse_exited`),
//! pointer events bubbling from the topmost node (Unreal's `OnMouseButtonDown` and kin, Godot's
//! `gui_input`) with every mouse button and press capture, the focused node's keys bubbling up
//! to the first ancestor that accepts them (`OnKeyDown`/`OnKeyUp`; M21 21.92, 21.98), and
//! visibility-in-tree changes (`OnVisibilityChanged`, `visibility_changed`).

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_script_protocol::input::KeyCode;
use concordia_script_protocol::input::MouseButton;
use concordia_script_protocol::ui::{
    PointerFilter, UiKeyAccept, UiKeyInput, UiPointerInput, UiPointerKind,
};

use super::{Signal, UiInput};
use crate::hit::{Hit, Index};
use crate::layout::UiLayout;

/// What the previous tick saw, so changes become signals. A play-world resource, never hashed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiSeen {
    hovered: BTreeSet<EntityId>,
    visible: BTreeMap<EntityId, bool>,
    pointer: Option<[f32; 2]>,
    /// The node that captured the pointer with a press, until every button is up.
    grab: Option<EntityId>,
    /// Buttons held since the capture.
    held: BTreeSet<MouseButton>,
}

/// One pointer event before it is addressed: what, which button, and its delta.
type PointerEvent = (UiPointerKind, Option<MouseButton>, [f32; 2]);

/// Where key events go: the node focused before the tick's keys, whether it is a text box being
/// typed in (it takes every key), and each node's [`UiKeyAccept`].
pub(super) struct KeyRoute<'a> {
    pub focused: Option<EntityId>,
    pub typing: bool,
    pub accepts: &'a BTreeMap<EntityId, UiKeyAccept>,
}

impl KeyRoute<'_> {
    /// Who gets `key`: the focused node, then its ancestors up to and including the first that
    /// accepts it (Godot's `gui_input` propagating until `accept_event`, Unreal's bubbling until
    /// `Handled`); a text box being typed in keeps it.
    pub(super) fn receivers(&self, index: &Index<'_>, key: KeyCode) -> Vec<EntityId> {
        let Some(f) = self.focused else {
            return Vec::new();
        };
        if self.typing {
            return vec![f];
        }
        let mut out = Vec::new();
        for id in index.ancestry(f) {
            out.push(id);
            if self.accepts.get(&id).is_some_and(|a| a.accepts(key)) {
                break;
            }
        }
        out
    }

    /// Whether a node on the focused path accepts `key`.
    pub(super) fn accepted(&self, index: &Index<'_>, key: KeyCode) -> bool {
        self.receivers(index, key)
            .last()
            .and_then(|id| self.accepts.get(id))
            .is_some_and(|a| a.accepts(key))
    }
}

impl UiSeen {
    /// The tick's hover, pointer, key and visibility signals, in that order; `nodes` are every
    /// UI node in the world (shown or not), `keys` where key events go.
    pub(super) fn notify(
        &mut self,
        index: &Index<'_>,
        layout: &UiLayout,
        hit: Option<&Hit>,
        input: &UiInput,
        nodes: &[EntityId],
        keys: &KeyRoute<'_>,
    ) -> Vec<(EntityId, Signal)> {
        let mut out = self.hover(index, hit);
        out.extend(self.pointer(index, layout, hit, input));
        out.extend(key_events(index, keys, input));
        out.extend(self.visibility(index, nodes));
        out
    }

    /// Leaves then enters, each by id: the hovered set is every node on the hit path that
    /// doesn't ignore the pointer.
    fn hover(&mut self, index: &Index<'_>, hit: Option<&Hit>) -> Vec<(EntityId, Signal)> {
        let now: BTreeSet<EntityId> = hit
            .map(|h| {
                h.path
                    .iter()
                    .copied()
                    .filter(|id| filter(index, *id) != Some(PointerFilter::Ignore))
                    .collect()
            })
            .unwrap_or_default();
        let left = self
            .hovered
            .difference(&now)
            .map(|id| (*id, Signal::Hover(false)));
        let entered = now
            .difference(&self.hovered)
            .map(|id| (*id, Signal::Hover(true)));
        let out = left.chain(entered).collect();
        self.hovered = now;
        out
    }

    /// The tick's pointer events (motion, button edges, wheel) for each receiver: from the
    /// capturing node while a press holds the pointer, else from the topmost node under it.
    fn pointer(
        &mut self,
        index: &Index<'_>,
        layout: &UiLayout,
        hit: Option<&Hit>,
        input: &UiInput,
    ) -> Vec<(EntityId, Signal)> {
        let was = std::mem::replace(&mut self.pointer, input.pointer);
        if self.grab.is_some_and(|g| !index.elements.contains_key(&g)) {
            self.release();
        }
        let Some(p) = input.pointer else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (kind, button, delta) in pointer_events(was, p, input) {
            let from = match (self.grab, hit) {
                (Some(g), _) => Some((g, None)),
                (None, Some(h)) => Some((h.node, Some(h.point))),
                (None, None) => None,
            };
            let receivers = from.map_or_else(Vec::new, |(node, _)| receivers(index, node));
            for &id in &receivers {
                let point = from.and_then(|(_, point)| point);
                let Some(at) = point.or_else(|| ui_point(layout, id, p)) else {
                    continue;
                };
                let position = layout
                    .nodes
                    .get(&id)
                    .map_or(at, |n| [at[0] - n.rect.x, at[1] - n.rect.y]);
                let event = UiPointerInput {
                    kind,
                    position,
                    delta,
                    button,
                };
                out.push((id, Signal::Pointer(event)));
            }
            self.capture(kind, button, receivers.first().copied());
        }
        out
    }

    /// A press over `receiver` captures the pointer; the last button up releases it.
    fn capture(
        &mut self,
        kind: UiPointerKind,
        button: Option<MouseButton>,
        receiver: Option<EntityId>,
    ) {
        let Some(button) = button else {
            return;
        };
        match kind {
            UiPointerKind::ButtonDown => {
                self.grab = self.grab.or(receiver);
                if self.grab.is_some() {
                    self.held.insert(button);
                }
            }
            UiPointerKind::ButtonUp => {
                self.held.remove(&button);
                if self.held.is_empty() {
                    self.release();
                }
            }
            _ => {}
        }
    }

    /// Ends a capture.
    fn release(&mut self) {
        self.grab = None;
        self.held.clear();
    }

    /// Nodes whose visibility in the tree flipped since the last tick (a node seen for the first
    /// time raises nothing; a removed one is forgotten).
    pub(super) fn visibility(
        &mut self,
        index: &Index<'_>,
        nodes: &[EntityId],
    ) -> Vec<(EntityId, Signal)> {
        let mut out = Vec::new();
        let mut now = BTreeMap::new();
        for &id in nodes {
            let shown = index.elements.contains_key(&id);
            if self.visible.get(&id).is_some_and(|was| *was != shown) {
                out.push((id, Signal::Visible(shown)));
            }
            now.insert(id, shown);
        }
        self.visible = now;
        out
    }
}

/// The tick's pointer events in order: motion, presses (the click's left first), releases, wheel.
fn pointer_events(was: Option<[f32; 2]>, p: [f32; 2], input: &UiInput) -> Vec<PointerEvent> {
    let mut events = Vec::new();
    if let Some(w) = was.filter(|w| *w != p) {
        events.push((UiPointerKind::Motion, None, [p[0] - w[0], p[1] - w[1]]));
    }
    let left = [
        (input.click.just_pressed, true),
        (input.click.just_released, false),
    ]
    .into_iter()
    .filter(|(edge, _)| *edge)
    .map(|(_, down)| (MouseButton::Left, down));
    let edges: Vec<(MouseButton, bool)> = left.chain(input.buttons.iter().copied()).collect();
    for down in [true, false] {
        let kind = match down {
            true => UiPointerKind::ButtonDown,
            false => UiPointerKind::ButtonUp,
        };
        events.extend(
            edges
                .iter()
                .filter(|(_, d)| *d == down)
                .map(|(b, _)| (kind, Some(*b), [0.0; 2])),
        );
    }
    if input.scroll != [0.0, 0.0] {
        events.push((UiPointerKind::Wheel, None, input.scroll));
    }
    events
}

/// The tick's key events, each to the focused node and up its ancestors until accepted.
fn key_events(index: &Index<'_>, route: &KeyRoute<'_>, input: &UiInput) -> Vec<(EntityId, Signal)> {
    let mut out = Vec::new();
    for &(key, pressed, echo) in &input.key_events {
        for id in route.receivers(index, key) {
            out.push((id, Signal::Key(UiKeyInput { key, pressed, echo })));
        }
    }
    out
}

/// The viewport point `p` in the UI space of `node`'s root.
fn ui_point(layout: &UiLayout, node: EntityId, p: [f32; 2]) -> Option<[f32; 2]> {
    let root = layout.nodes.get(&node)?.root;
    let laid = layout.roots.iter().find(|r| r.entity == root)?;
    Some(laid.map.unapply(p))
}

/// A node's pointer filter (`None` when it isn't in the scene).
fn filter(index: &Index<'_>, id: EntityId) -> Option<PointerFilter> {
    index.elements.get(&id).map(|e| e.node.pointer)
}

/// Who gets a pointer event: `node`, then its ancestors up to and including the first that stops
/// the pointer, skipping those that ignore it (Godot's pass-through `mouse_filter`).
fn receivers(index: &Index<'_>, node: EntityId) -> Vec<EntityId> {
    let mut out = Vec::new();
    for id in index.ancestry(node) {
        match filter(index, id) {
            Some(PointerFilter::Ignore) | None => continue,
            Some(PointerFilter::Stop) => {
                out.push(id);
                break;
            }
            Some(PointerFilter::Auto) => out.push(id),
        }
    }
    out
}
