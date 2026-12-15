//! Widget trees from scripts (M21 21.37), the Unreal way: UMG's `CreateWidget` with typed widget
//! classes, `AddToViewport` and `RemoveFromParent`; Godot's `Control` nodes, `add_child` and
//! `queue_free`. A [`Widget`] is the engine's own UI components (`concordia-ui`'s types, shared
//! through the protocol) and its children; [`RunCtx::create_widget`] spawns the tree in one run,
//! each child parented to its widget, and returns the top widget's target.

use concordia_core::id::EntityId;
use concordia_script_protocol::Target;
use concordia_script_protocol::Value;
use concordia_script_protocol::ui::{
    NavDir, UiComponent, UiFocusRequest, UiGeometry, UiNavigation, UiNode, UiRoot, UiState,
};

use super::{RunCtx, value};

/// The most widgets one tree may hold.
pub const MAX_WIDGETS: usize = 4096;

/// A widget: its components (each checked when added) and its children, in order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Widget {
    components: Vec<Value>,
    children: Vec<Widget>,
}

impl Widget {
    /// A widget laid out by `node` (a `Control`).
    pub fn new(node: &UiNode) -> Result<Self, String> {
        Self::default().with(node)
    }

    /// A screen root (`AddToViewport`): a `UiRoot` canvas and its `UiNode`.
    pub fn root(root: &UiRoot, node: &UiNode) -> Result<Self, String> {
        Self::default().with(root)?.with(node)
    }

    /// Adds a UI component (text, image, style, button, ...), checked first.
    pub fn with<T: UiComponent>(mut self, component: &T) -> Result<Self, String> {
        component.check_component().map_err(|e| e.to_string())?;
        self.components.push(value(component)?);
        Ok(self)
    }

    /// Adds any other component (a module's own, or `Name`).
    pub fn with_value(mut self, component: Value) -> Self {
        self.components.push(component);
        self
    }

    /// Adds a child widget after the others.
    pub fn child(mut self, child: Widget) -> Self {
        self.children.push(child);
        self
    }

    /// Widgets in the tree, this one included.
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Widget::count).sum::<usize>()
    }
}

impl RunCtx<'_> {
    /// Spawns `widget`'s tree, under `parent` if given (an existing widget, or a spawn of this
    /// run); returns the top widget's target. Children keep their order (`UiNode.order` then
    /// spawn order).
    pub fn create_widget(
        &mut self,
        widget: &Widget,
        parent: Option<Target>,
    ) -> Result<Target, String> {
        let count = widget.count();
        if count > MAX_WIDGETS {
            return Err(format!(
                "a widget tree holds at most {MAX_WIDGETS} widgets, got {count}"
            ));
        }
        let top = self.spawn_widget(widget);
        if let Some(parent) = parent {
            self.set_parent(top, parent);
        }
        Ok(top)
    }

    /// Where layout last placed widget `id` (M21 21.43; Unreal's `GetCachedGeometry`, Godot's
    /// `Control.size`, `get_rect`, `global_position`), or `None` before its first layout. Declare
    /// `looks_up::<UiGeometry>()`; a processor reading its own widgets can `reads::<UiGeometry>()`
    /// instead. It is the layout at the start of this tick: edits made this tick show next tick.
    pub fn cached_geometry(&self, id: EntityId) -> Result<Option<UiGeometry>, String> {
        self.find_component::<UiGeometry>(id)
    }

    /// Gives `widget` keyboard focus next tick (M21 21.49; Unreal's `SetFocus` /
    /// `SetUserFocus`, Godot's `grab_focus`); a widget that can't take focus ignores it.
    pub fn set_focus(&mut self, widget: impl Into<Target>) -> Result<(), String> {
        self.signal(widget, &UiFocusRequest { focus: true })
    }

    /// Takes keyboard focus from `widget` next tick if it has it (Godot's `release_focus`).
    pub fn clear_focus(&mut self, widget: impl Into<Target>) -> Result<(), String> {
        self.signal(widget, &UiFocusRequest { focus: false })
    }

    /// The widget with keyboard focus as this tick began, if any (Unreal's
    /// `HasKeyboardFocus` asked the other way, Godot's `gui_get_focus_owner`); declare
    /// `looks_up::<UiState>()`.
    pub fn focused_widget(&self) -> Result<Option<EntityId>, String> {
        let states = self.lookup::<UiState>()?;
        for id in states.ids() {
            if states.get(*id)?.is_some_and(|s| s.focused) {
                return Ok(Some(*id));
            }
        }
        Ok(None)
    }

    /// Whether `widget` has keyboard focus as this tick began (`HasKeyboardFocus`, Godot's
    /// `has_focus`); declare `looks_up::<UiState>()`.
    pub fn has_focus(&self, widget: EntityId) -> Result<bool, String> {
        Ok(self
            .find_component::<UiState>(widget)?
            .is_some_and(|s| s.focused))
    }

    /// Where the UI's navigation goes from `widget` toward `dir`, as the last layout found it
    /// (M21 21.49; Unreal's navigation rules, Godot's `find_valid_focus_neighbor`,
    /// `find_next_valid_focus`, `find_prev_valid_focus`): `None` when nothing is that way or
    /// `widget` can't take focus. Declare `looks_up::<UiNavigation>()`.
    pub fn focus_neighbor(
        &self,
        widget: EntityId,
        dir: NavDir,
    ) -> Result<Option<EntityId>, String> {
        Ok(self
            .find_component::<UiNavigation>(widget)?
            .and_then(|n| n.toward(dir)))
    }

    /// Removes a widget and everything under it (`RemoveFromParent`).
    pub fn remove_widget(&mut self, widget: impl Into<Target>) {
        self.despawn_tree(widget);
    }

    fn spawn_widget(&mut self, widget: &Widget) -> Target {
        let me = self.spawn(widget.components.clone());
        for child in &widget.children {
            let spawned = self.spawn_widget(child);
            self.set_parent(spawned, me);
        }
        me
    }
}
