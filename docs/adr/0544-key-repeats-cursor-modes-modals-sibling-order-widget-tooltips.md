# ADR-0544: Key repeats, cursor modes, modal boxes, sibling order, an entity-exists query and widget tooltips
- Status: Proposed (M21 21.109, 2026-12-23)
- Date: 2026-12-23
- Builds on: ADR-0533 (per-control key input), ADR-0527 (`ui.interact` as an input system), M21 21.37's script edits

## Context
The stand-in audit's items 37 and 38, and the reference port's tooltip gap, listed six things scripts and the UI could not do:
- **Key repeats.** The platform dropped OS key repeats, so `InputEvent.is_echo()` was always false and a held arrow moved focus once. Unreal delivers `IE_Repeat`; Godot sends the key again with `echo` set, and `is_action_pressed` skips echoes unless `allow_echo` is set.
- **Cursor modes.** Nothing could hide, capture or confine the OS cursor. Godot has `Input.mouse_mode` (visible, hidden, captured, confined, confined hidden); Unreal has `SetShowMouseCursor` and the viewport's mouse lock and capture.
- **Modal dialogs.** There was no popup or dialog. A UMG modal takes focus and blocks the input below it (`SetInputMode` UI-only). Godot's exclusive `Popup`/`AcceptDialog` does the same, a `Popup` hides on a press outside, and an `AcceptDialog` closes on `ui_cancel`.
- **Sibling order.** Scripts could not reorder children. Godot has `move_child`, and UMG has `InsertChildAt`/`ShiftChild`. UI children already sorted by `UiNode.order`, but roots sorted by `z` and then id only.
- **Entity exists.** There was no `is_instance_valid` (Unreal's `IsValid`). Scripts had to infer it from their batch.
- **Widget tooltips.** `UiTooltip` showed text only. Unreal has `UWidget::SetToolTip(UWidget*)` and Godot has `_make_custom_tooltip`.

## Decision
1. `InputEvent::Key` gains `echo` (serde default false, not written when false, so older recordings are unchanged). The platform sends winit's repeats as `pressed: true, echo: true`. A repeat changes no device or action state. It reaches listeners (`InputMessage::is_echo`, `is_action_pressed` skips it, `is_action_pressed_or_echo` does not) and the focused node's `UiKeyInput.echo`. It also presses again the `ui_*` focus and widget keys bound to it; Tab's repeat goes back while Shift is held. Repeats are input events, so replays record them.
2. `CursorMode` (Visible, Hidden, Captured, Confined, ConfinedHidden; Godot's five) is a play-world resource. Scripts set it with `Command::SetCursorMode` (WIT `queries.set-cursor-mode`), it carries across a level change, and `input.cursor_mode` reads it. `WindowApp` gains `cursor_mode` and `idle`. The windowed player polls the mode whenever the event loop goes idle (at least every 100 ms) and applies it with winit's visibility and grab. A lock the platform lacks falls back to confining.
3. `UiModal { close_on_outside_press, close_on_cancel }` is a UI component. While shown, the frontmost modal (last in tree order) holds input: hits reach only its subtree, the pointer and the keys are consumed, focus moves to its first navigable widget, and Tab and the arrows stay inside it. A press outside hides it (`UiNode.visible = false`) when `close_on_outside_press` is set, and so does `ui_cancel` when `close_on_cancel` is set, unless a widget accepted the key or a list is open.
4. `Command::MoveChild { child, index }` (WIT `edits.move-child`, `ctx.move_child`) renumbers the `UiNode.order` of the UI nodes that share the child's parent, 0 and up in their new order. A negative index counts from the end, an index out of range clamps, and a child without a `UiNode` is refused. Screen roots now sort by (`z`, `UiNode.order`, id), so the roots of one canvas layer can be reordered too.
5. `WorldQuery::entity_exists` (WIT `queries.entity-exists`, `ctx.entity_exists`) reads the play world's ids as the phase began. Structural changes wait for the phase's end, so a despawn queued in a run still reads true until then, as Godot's `queue_free` keeps a node until the frame ends. The host shares one sorted snapshot per id-set version. terra's entity table gains a version from a global counter, and `View::{contains, entity_ids, entity_version}` expose it.
6. `UiTooltip.content: Option<EntityId>` names a UI root whose tree is the tooltip. The tree is kept only while that tooltip shows. It is laid out at its minimum size, `TIP_OFFSET` from the hover point, inside the canvas, drawn after every other root, and never hit or focused. The text tip is not drawn then, and the text may be empty.

## Consequences
- A held key now sends events every OS repeat. Scripts that treated every key press as an edge must use `is_action_pressed`, which skips repeats, or check `is_echo`.
- The cursor mode is applied up to 100 ms after a script sets it, and on the next event at the latest.
- Only UI nodes have a sibling order. Godot's process order among non-UI siblings is still entity-id order.
- `entity_exists` costs one id-set copy per structural change, shared by every processor of a module, and a binary search per call.
- A modal is a flag on an ordinary node, not a separate window. The tree order picks the frontmost of two shown modals.
- `DynamicValue::from_json` fills a missing struct field from its own type's default when the whole default's JSON skips it (`skip_serializing_if`). Before this, a camera spawned from JSON took a zero SSAO radius and refused every patch.
