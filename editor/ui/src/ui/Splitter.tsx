// A draggable divider between two panes (M20 20.4). The size it controls is clamped and saved per
// key (a tab kind's layout), so each editor reopens as it was left. Arrow keys move it too.
import { useCallback, useState } from "react";

import "./styles";

/** Where sizes persist (localStorage in the editor; a map in tests). */
export interface SizeStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

const PREFIX = "concordia.split.";
/** Pixels an arrow key moves a divider. */
export const KEY_STEP = 16;

/** `size` held to `min..=max`; anything not finite is `min`. */
export function clampSize(size: number, min: number, max: number): number {
  if (!Number.isFinite(size)) return min;
  return Math.round(Math.min(Math.max(size, min), Math.max(min, max)));
}

/** The saved size for `key`, clamped, or `fallback`. */
export function loadSize(store: SizeStore | undefined, key: string, fallback: number, min: number, max: number) {
  const saved = Number(store?.getItem(PREFIX + key) ?? Number.NaN);
  return clampSize(Number.isFinite(saved) ? saved : fallback, min, max);
}

const browserStore = (): SizeStore | undefined => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
};

/** A pane size that persists under `key`. */
export function usePaneSize(key: string, fallback: number, min: number, max: number, store = browserStore()) {
  const [size, setSize] = useState(() => loadSize(store, key, fallback, min, max));
  const set = useCallback(
    (next: number) => {
      const clamped = clampSize(next, min, max);
      setSize(clamped);
      store?.setItem(PREFIX + key, String(clamped));
    },
    [key, min, max, store],
  );
  return [size, set] as const;
}

interface Props {
  /** "vertical": a divider between columns (drag left/right); "horizontal": between rows. */
  orientation: "vertical" | "horizontal";
  label: string;
  size: number;
  min: number;
  max: number;
  onSize: (size: number) => void;
  /** The pane grows when the pointer moves this way: 1 (right/down) or -1 (left/up). */
  grows?: 1 | -1;
}

/** The divider itself; the caller lays the panes out with `size`. */
export function Splitter({ orientation, label, size, min, max, onSize, grows = 1 }: Props) {
  const vertical = orientation === "vertical";
  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    const start = vertical ? e.clientX : e.clientY;
    const from = size;
    const target = e.currentTarget;
    target.setPointerCapture?.(e.pointerId);
    const move = (m: PointerEvent) =>
      onSize(clampSize(from + ((vertical ? m.clientX : m.clientY) - start) * grows, min, max));
    const up = () => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", up);
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", up);
  };
  const onKeyDown = (e: React.KeyboardEvent) => {
    const less = vertical ? "ArrowLeft" : "ArrowUp";
    const more = vertical ? "ArrowRight" : "ArrowDown";
    if (e.key !== less && e.key !== more) return;
    e.preventDefault();
    onSize(clampSize(size + (e.key === more ? KEY_STEP : -KEY_STEP) * grows, min, max));
  };
  return (
    <div
      role="separator"
      tabIndex={0}
      aria-label={label}
      aria-orientation={orientation}
      aria-valuenow={size}
      aria-valuemin={min}
      aria-valuemax={max}
      className="cn-splitter cn-focusable"
      data-orientation={orientation}
      onPointerDown={onPointerDown}
      onKeyDown={onKeyDown}
    />
  );
}
