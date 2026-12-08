// Menus as data: the entries of a menu bar dropdown or a context menu, and their dismissal.
import { useEffect, useRef } from "react";

import "./styles";

/** One menu entry. */
export interface MenuItem {
  label: string;
  /** Shown on the right, e.g. "⌘S". */
  shortcut?: string;
  /** Default true. */
  enabled?: boolean;
  /** A check box item (View menu toggles) when defined. */
  checked?: boolean;
  /** A tooltip (why a greyed item is greyed, say). */
  hint?: string;
  run: () => void;
}

/** A top-level menu. */
export interface Menu {
  label: string;
  items: (MenuItem | "separator")[];
}

/** Where a menu bar's dropdown opens: under its title. */
export const dropdown: React.CSSProperties = { position: "absolute", top: "100%", left: 0 };

/** Calls `onClose` on Escape or a press outside `root`, while `active`. */
export function useDismiss(root: React.RefObject<HTMLElement | null>, active: boolean, onClose: () => void): void {
  const latest = useRef(onClose);
  useEffect(() => {
    latest.current = onClose;
  });
  useEffect(() => {
    if (!active) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent && e.key !== "Escape") return;
      if (e instanceof MouseEvent && root.current?.contains(e.target as Node)) return;
      latest.current();
    };
    window.addEventListener("keydown", close);
    window.addEventListener("mousedown", close);
    return () => {
      window.removeEventListener("keydown", close);
      window.removeEventListener("mousedown", close);
    };
  }, [root, active]);
}

/** A list of menu entries (a menu bar popup or a context menu); choosing one calls `onDone`, then the item. */
export function MenuList({
  label,
  items,
  style,
  onDone,
}: {
  label: string;
  items: Menu["items"];
  /** Placement: `dropdown`, or a fixed position for a context menu. */
  style: React.CSSProperties;
  onDone: () => void;
}) {
  return (
    <div role="menu" aria-label={label} className="cn-menu" style={style}>
      {items.length === 0 && (
        <div className="cn-menu-item" aria-disabled="true" style={{ fontStyle: "italic" }}>
          Nothing here yet
        </div>
      )}
      {items.map((item, i) =>
        item === "separator" ? (
          <hr key={i} />
        ) : (
          <button
            key={item.label}
            type="button"
            className="cn-menu-item cn-focusable"
            role={item.checked === undefined ? "menuitem" : "menuitemcheckbox"}
            aria-checked={item.checked}
            aria-disabled={item.enabled === false}
            title={item.hint}
            onClick={() => {
              if (item.enabled === false) return;
              onDone();
              item.run();
            }}
          >
            <span>
              {item.checked === undefined ? "" : item.checked ? "✓ " : " "}
              {item.label}
            </span>
            {item.shortcut !== undefined && <span className="cn-menu-shortcut">{item.shortcut}</span>}
          </button>
        ),
      )}
    </div>
  );
}
