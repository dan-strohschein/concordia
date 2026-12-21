//! Node-level pointer and visibility signals (M21 21.91, ADR-0526): hover enter/leave along the
//! hit path (Unreal's `OnMouseEnter`/`OnMouseLeave`, Godot's `mouse_entered`/`mouse_exited`),
//! pointer events bubbling from the topmost node (Unreal's `OnMouseButtonDown` and kin, Godot's
//! `gui_input`), and visibility-in-tree changes (`OnVisibilityChanged`, `visibility_changed`).

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_script_protocol::ui::{PointerFilter, UiPointerInput, UiPointerKind};

use super::{Signal, UiInput};
use crate::hit::{Hit, Index};
use crate::layout::UiLayout;

/// What the previous tick saw, so changes become signals. A play-world resource, never hashed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiSeen {
    hovered: BTreeSet<EntityId>,
    visible: BTreeMap<EntityId, bool>,
    pointer: Option<[f32; 2]>,
}

impl UiSeen {
    /// The tick's hover, pointer and visibility signals, in that order; `nodes` are every UI
    /// node in the world (shown or not).
    pub(super) fn notify(
        &mut self,
        index: &Index<'_>,
        layout: &UiLayout,
        hit: Option<&Hit>,
        input: &UiInput,
        nodes: &[EntityId],
    ) -> Vec<(EntityId, Signal)> {
        let mut out = self.hover(index, hit);
        out.extend(self.pointer(index, layout, hit, input));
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

    /// The tick's pointer events (motion, button edges, wheel) for each receiver.
    fn pointer(
        &mut self,
        index: &Index<'_>,
        layout: &UiLayout,
        hit: Option<&Hit>,
        input: &UiInput,
    ) -> Vec<(EntityId, Signal)> {
        let was = std::mem::replace(&mut self.pointer, input.pointer);
        let (Some(hit), Some(p)) = (hit, input.pointer) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        if let Some(w) = was.filter(|w| *w != p) {
            events.push((UiPointerKind::Motion, [p[0] - w[0], p[1] - w[1]]));
        }
        if input.click.just_pressed {
            events.push((UiPointerKind::ButtonDown, [0.0; 2]));
        }
        if input.click.just_released {
            events.push((UiPointerKind::ButtonUp, [0.0; 2]));
        }
        if input.scroll != [0.0, 0.0] {
            events.push((UiPointerKind::Wheel, input.scroll));
        }
        let receivers = receivers(index, hit);
        let mut out = Vec::new();
        for (kind, delta) in events {
            for &id in &receivers {
                let position = layout.nodes.get(&id).map_or(hit.point, |n| {
                    [hit.point[0] - n.rect.x, hit.point[1] - n.rect.y]
                });
                let event = UiPointerInput {
                    kind,
                    position,
                    delta,
                };
                out.push((id, Signal::Pointer(event)));
            }
        }
        out
    }

    /// Nodes whose visibility in the tree flipped since the last tick (a node seen for the first
    /// time raises nothing; a removed one is forgotten).
    fn visibility(&mut self, index: &Index<'_>, nodes: &[EntityId]) -> Vec<(EntityId, Signal)> {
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

/// A node's pointer filter (`None` when it isn't in the scene).
fn filter(index: &Index<'_>, id: EntityId) -> Option<PointerFilter> {
    index.elements.get(&id).map(|e| e.node.pointer)
}

/// Who gets a pointer event: the hit node, then its ancestors up to and including the first that
/// stops the pointer, skipping those that ignore it (Godot's pass-through `mouse_filter`).
fn receivers(index: &Index<'_>, hit: &Hit) -> Vec<EntityId> {
    let mut out = Vec::new();
    for id in index.ancestry(hit.node) {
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
