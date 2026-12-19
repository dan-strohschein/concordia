# ADR-0508: UI slot alignment, per-state tab and button looks, imported fonts and four more keys
- Status: Proposed (M21 21.77, 2026-12-19)
- Date: 2026-12-19
- Builds on: ADR-0060 (in-game UI), ADR-0484 (widget render transforms), M21 21.25 (Godot widgets onto UMG's)

## Context
The reference port's import review listed UI gaps: labels drawn in the default font although the engine's `UiStyle.font` exists (the interchange had no font), HUD badges drawn unrotated although `UiNode.render` exists (the importer never declared `rotation` read), tab titles in the default look (`UiTabs` had no style), panel text on the panel edge (style-box content margins dropped), 50 px icons stretched in 60 px slots (no shrink alignment), a close button with no hover picture, inventory slots drawn as plain panels instead of darkening (a subtract `CanvasItemMaterial`), and debug actions bound to `[`, `]`, `\` and keypad Enter unbound. Unreal's forms: Slate font info, UMG's Render Transform, slot `HorizontalAlignment`/`VerticalAlignment`, Border padding, `FButtonStyle`'s per-state brushes and CommonUI's tab button style, and `EKeys` (`LeftBracket`, `RightBracket`, `Backslash`, the keypad Enter).

## Decision
1. **Slot alignment.** `UiNode.align_h` / `align_v` (`Align`, default `Stretch` = as the parent places it; not written when `Stretch`). In a stack or grid cell they are the child's `justify_self`/`align_self`; in a flex line only the cross axis applies (the main axis is the line's, as in UMG's boxes with `Fill` slots). Interchange `IxUiPlacement::InFlow.align_h`/`align_v` (`IxUiAlign`: Fill, Start, Center, End); Godot's size flags map (FILL, else SHRINK_CENTER, SHRINK_END, else begin); a shrink along a row's or column's own axis is reported Approximated.
2. **Tab looks.** `UiTabs.styles: TabStyles { selected, unselected, hovered }`, each a `TabLook { style: UiStyle, image: Option<UiNinePatch> }`: the tab's fill, border and corners, a nine-part picture over them and the title colour; the hovered look's unset fields come from the unselected one. The hovered tab is `UiState.item` while the widget is hovered (set by hit testing, as an open list's row). Unset looks keep the default drawing. Tab padding stays fixed (the source's box margins are reported).
3. **Button pictures.** `UiImage.states: ImageStates { hovered, pressed, disabled, focused }` (`UiImage::for_state`; pressed falls back to hovered, the rest to the resting picture). Interchange `IxUiWidget::ImageButton.states`; Godot's `TextureButton` textures map (a focused picture replaces the state's, reported).
4. **Fonts.** `IxUiStyle.font` (a font asset) lowered to `UiStyle.font`; theme overrides (`font`, a rich label's `normal_font`), `LabelSettings.font` and theme `fonts/font` and `default_font` map when they name a TTF or OTF file (embedded font resources and the bold/italic/mono rich fonts are reported).
5. **Content margins.** A control's resting style box's content margins set 0 or more become its `padding` (a margin container's margins add); unset (−1) margins are not derived from borders or texture margins.
6. **Subtract blend.** The engine's UI (like Unreal's) has no subtract blend, so a subtract `CanvasItemMaterial` makes the box's own colour black (`self_modulate` × (0, 0, 0, 1)): it darkens what is under it to `dst × (1 − a)` where Godot gives `dst − c·a`; reported Approximated. Other blends draw mixed (reported).
7. **Keys.** `KeyCode::BracketLeft`, `BracketRight`, `Backslash`, `NumpadEnter` (appended), mapped from winit; keypad Enter also edits as Enter.

## Consequences
- The review's 59 UI and key entries close or become honest approximations. New fields are skipped when default, so existing scenes and snapshots are unchanged.
- Interchange 1.53; `KeyCode`, `UiNode`, `UiTabs` and `UiImage` schemas grow (editor schemas regenerated). No WIT, codec or Engine API change.

## References
Epic's public UMG/Slate docs (Slot alignment, Border padding, `FButtonStyle`, Render Transform, Slate font info), CommonUI's tab list and button style docs, `EKeys`; Godot's class reference (`Control.size_flags_*`, `rotation`, `pivot_offset`, `StyleBox.content_margin_*`, `TextureButton`, `TabContainer` theme items, `LabelSettings`, `CanvasItemMaterial.blend_mode`, `Theme.default_font`). Docs only (clean room).
