// The menu bar: menus as data, opened by click, closed by choosing, Escape or clicking elsewhere.
// While one menu is open, hovering another switches to it (as in Godot and native menu bars).
import { useRef, useState } from "react";

import { dropdown, type Menu, MenuList, useDismiss } from "../ui/Menu";

export type { Menu, MenuItem } from "../ui/Menu";

const bar: React.CSSProperties = { display: "flex", gap: 2, position: "relative" };
const top = (open: boolean): React.CSSProperties => ({
  background: open ? "color-mix(in srgb, var(--c-ion) 14%, transparent)" : "transparent",
  border: "1px solid transparent",
  borderRadius: "var(--radius-sm)",
  color: "inherit",
  padding: "3px 8px",
  font: "inherit",
});

export function MenuBar({ menus }: { menus: Menu[] }) {
  const [open, setOpen] = useState<string>();
  const root = useRef<HTMLDivElement>(null);
  useDismiss(root, open !== undefined, () => setOpen(undefined));
  return (
    <div ref={root} role="menubar" style={bar}>
      {menus.map((menu) => (
        <div key={menu.label} style={{ position: "relative" }}>
          <button
            role="menuitem"
            className="cn-focusable"
            aria-haspopup="menu"
            aria-expanded={open === menu.label}
            style={top(open === menu.label)}
            onClick={() => setOpen(open === menu.label ? undefined : menu.label)}
            onMouseEnter={() => open !== undefined && setOpen(menu.label)}
          >
            {menu.label}
          </button>
          {open === menu.label && (
            <MenuList label={menu.label} items={menu.items} style={dropdown} onDone={() => setOpen(undefined)} />
          )}
        </div>
      ))}
    </div>
  );
}
