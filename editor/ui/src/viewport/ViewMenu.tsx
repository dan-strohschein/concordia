// The viewport's View menu: camera presets, toggles and display modes, with the current ones checked.
import { useRef, useState } from "react";

import { Icon } from "../icons/Icon";
import { Button } from "../ui/Button";
import { type Menu, MenuList, useDismiss } from "../ui/Menu";
import { VIEW_MODES, type ViewModeId } from "./tools";

/** What the menu shows as checked, and the debug layers the engine offers. */
export interface ViewState {
  grid: boolean;
  ortho: boolean;
  viewMode: ViewModeId;
  available: readonly string[];
  debug: readonly string[];
}

/** Plain names for the engine's AI layers; any other shows as the engine calls it. */
const LAYERS: Record<string, string> = {
  ai_senses: "AI: what they sense",
  ai_memory: "AI: whom they remember",
  ai_turns: "AI: turns they hold",
  ai_places: "AI: places they take",
  ai_queries: "AI: position queries",
};

/** The menu's entries; each runs `choose` with the same choice strings the viewport handles. */
export function viewMenuItems(state: ViewState, choose: (choice: string) => void): Menu["items"] {
  const item = (label: string, choice: string, extra: { checked?: boolean; shortcut?: string } = {}) => ({
    label,
    run: () => choose(choice),
    ...extra,
  });
  return [
    item("Grid", "grid", { checked: state.grid }),
    item("Orthographic", "ortho", { checked: state.ortho, shortcut: "Num 5" }),
    item("Focus selection", "focus", { shortcut: "F" }),
    "separator",
    item("Front", "front", { shortcut: "Num 1" }),
    item("Right", "right", { shortcut: "Num 3" }),
    item("Top", "top", { shortcut: "Num 7" }),
    item("Isometric", "iso"),
    "separator",
    ...VIEW_MODES.map((m) => item(m.label, `mode:${m.id}`, { checked: m.id === state.viewMode })),
    ...(state.available.length > 0 ? (["separator"] as const) : []),
    ...state.available.map((l) => item(LAYERS[l] ?? l, `layer:${l}`, { checked: state.debug.includes(l) })),
  ];
}

/** The "View" button and its dropdown. */
export function ViewMenu({ state, onChoose }: { state: ViewState; onChoose: (choice: string) => void }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useDismiss(root, open, () => setOpen(false));
  return (
    <div ref={root} style={{ position: "relative" }}>
      <Button aria-label="View options" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        <Icon name="view" size={14} /> View <Icon name="caretDown" size={10} />
      </Button>
      {open && (
        <MenuList
          label="Viewport view"
          items={viewMenuItems(state, onChoose)}
          style={{ position: "absolute", top: "100%", right: 0, zIndex: 10, maxHeight: "70vh", overflowY: "auto" }}
          onDone={() => setOpen(false)}
        />
      )}
    </div>
  );
}
