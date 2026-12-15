//! Focus from gameplay (M21 21.49, ADR-0484): Unreal's `UWidget::SetFocus` / `SetUserFocus`,
//! `HasKeyboardFocus` and its navigation rules; Godot's `grab_focus`, `release_focus`,
//! `gui_get_focus_owner` and `find_valid_focus_neighbor`.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A signal: give the target widget keyboard focus (`focus: true`; `SetFocus`, `grab_focus`) or
/// take it away if it has it (`false`; `release_focus`). Raised on tick t, `ui.interact` applies
/// it on tick t + 1, before that tick's input, with `UiFocusChanged` as for any move. A widget
/// that can't take focus (not interactive, disabled or not laid out) ignores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "UI")]
pub struct UiFocusRequest {
    /// Take focus (else give it up).
    pub focus: bool,
}

/// Where the UI's navigation goes from a focusable widget, as the last layout found it (engine
/// written by `ui.interact` beside `UiGeometry`, only when it changed): the explicit `UiFocus`
/// neighbours, else the nearest focusable widget that way (arrows) or the Tab order (next and
/// previous, wrapping). Unreal's navigation rules resolved; Godot's `find_valid_focus_neighbor`
/// and `find_next_valid_focus` / `find_prev_valid_focus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "UI", default)]
#[serde(default, deny_unknown_fields)]
pub struct UiNavigation {
    /// Up arrow / d-pad up goes here.
    pub up: Option<EntityId>,
    /// Down goes here.
    pub down: Option<EntityId>,
    /// Left goes here.
    pub left: Option<EntityId>,
    /// Right goes here.
    pub right: Option<EntityId>,
    /// Tab goes here.
    pub next: Option<EntityId>,
    /// Shift-Tab goes here.
    pub prev: Option<EntityId>,
}

/// A navigation direction (Unreal's `EUINavigation`, Godot's `Side` plus next and previous).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NavDir {
    /// Up.
    Up,
    /// Down.
    Down,
    /// Left.
    Left,
    /// Right.
    Right,
    /// Next in Tab order.
    Next,
    /// Previous in Tab order.
    Prev,
}

impl UiNavigation {
    /// The widget `dir` goes to.
    pub fn toward(&self, dir: NavDir) -> Option<EntityId> {
        match dir {
            NavDir::Up => self.up,
            NavDir::Down => self.down,
            NavDir::Left => self.left,
            NavDir::Right => self.right,
            NavDir::Next => self.next,
            NavDir::Prev => self.prev,
        }
    }
}
