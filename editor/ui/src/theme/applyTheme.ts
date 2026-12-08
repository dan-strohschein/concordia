// Applies the tokens as CSS variables, so styles say `var(--c-ion)` instead of a value.
import { colour, font, kind, motion, node, pinType, radius, size, space } from "./tokens";

const px = (n: number) => `${n}px`;
const ms = (n: number) => `${n}ms`;

/** Every token as a CSS variable: `--c-*`, `--k-*`, `--n-*` (node families), `--t-*` (pin types), `--font-*`, `--size-*`, `--radius-*`, `--space-*`, `--motion-*`. */
export function cssVariables(): Record<string, string> {
  const group = <T extends Record<string | number, string | number>>(
    prefix: string,
    values: T,
    unit: (v: T[keyof T]) => string,
  ) => Object.entries(values).map(([k, v]) => [`--${prefix}-${k}`, unit(v as T[keyof T])] as const);
  return Object.fromEntries([
    ...group("c", colour, String),
    ...group("k", kind, String),
    ...group("n", node, String),
    ...group("t", pinType, String),
    ...group("font", font, String),
    ...group("size", size, (v) => px(v)),
    ...group("radius", radius, (v) => px(v)),
    ...group("space", space, (v) => px(v)),
    ...group("motion", motion, (v) => ms(v)),
  ]);
}

/** Writes every variable onto `root` (the document element at startup) and marks it dark. */
export function applyTheme(root: HTMLElement): void {
  if (!(root instanceof HTMLElement)) throw new TypeError("applyTheme needs an HTML element");
  for (const [name, value] of Object.entries(cssVariables())) root.style.setProperty(name, value);
  root.style.setProperty("color-scheme", "dark");
}
