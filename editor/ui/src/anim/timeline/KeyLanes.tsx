// The dope sheet (M20 20.7): one lane of key diamonds per channel. Click selects a key (Shift or
// Ctrl adds to the selection), dragging on empty space box-selects, and dragging a selected key moves
// the whole selection, saved once on release.
import { useState } from "react";

import { clampMove, keyId, type KeyId, type KeyRow, keysInBox, movedSelection } from "./keys";
import { frameToPx, type TimeScale } from "./model";
import { LANE_HEIGHT } from "./NotifyTrack";

interface Props {
  label: string;
  rows: readonly KeyRow[];
  scale: TimeScale;
  width: number;
  frames: number;
  selection: ReadonlySet<KeyId>;
  onSelection: (selection: Set<KeyId>) => void;
  /** The selection dragged `by` whole frames (already held inside the clip). */
  onMove?: ((by: number) => void) | undefined;
  onKeyMenu?: ((id: KeyId, x: number, y: number) => void) | undefined;
}

type Gesture =
  { kind: "box"; x0: number; y0: number; x1: number; y1: number } | { kind: "move"; x: number; dx: number };

/** A press that moves less than this is a click. */
const SLOP = 3;

export function KeyLanes({ label, rows, scale, width, frames, selection, onSelection, onMove, onKeyMenu }: Props) {
  const [gesture, setGesture] = useState<Gesture>();
  const by = gesture?.kind === "move" ? clampMove(selection, gesture.dx / scale.pxPerFrame, frames) : 0;
  const local = (e: React.PointerEvent<HTMLElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  return (
    <div
      role="grid"
      aria-label={label}
      aria-multiselectable
      className="cn-tl-keys"
      style={{ height: rows.length * LANE_HEIGHT, width }}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture?.(e.pointerId);
        const { x, y } = local(e);
        setGesture({ kind: "box", x0: x, y0: y, x1: x, y1: y });
      }}
      onPointerMove={(e) => {
        if (gesture === undefined) return;
        const { x, y } = local(e);
        setGesture(gesture.kind === "box" ? { ...gesture, x1: x, y1: y } : { ...gesture, dx: x - gesture.x });
      }}
      onPointerUp={(e) => {
        const g = gesture;
        setGesture(undefined);
        if (g === undefined) return;
        if (g.kind === "move") {
          if (by !== 0) {
            onMove?.(by);
            onSelection(movedSelection(selection, by));
          }
          return;
        }
        const { x, y } = local(e);
        const box = { x0: g.x0, y0: g.y0, x1: x, y1: y };
        if (Math.hypot(x - g.x0, y - g.y0) < SLOP) {
          if (!e.shiftKey && !e.ctrlKey && !e.metaKey) onSelection(new Set());
          return;
        }
        const inside = keysInBox(rows, scale, LANE_HEIGHT, box);
        onSelection(e.shiftKey || e.ctrlKey || e.metaKey ? new Set([...selection, ...inside]) : inside);
      }}
    >
      {rows.map((row) => (
        <div
          key={row.channel}
          role="row"
          aria-label={row.channel}
          className="cn-tl-lane"
          style={{ height: LANE_HEIGHT }}
        >
          {row.keys.map((k) => {
            const id = keyId(row.channel, k.frame);
            const picked = selection.has(id);
            const x = frameToPx(scale, k.frame + (picked ? by : 0));
            return (
              <span
                key={id}
                role="gridcell"
                aria-label={`${row.channel} key at ${k.frame}`}
                aria-selected={picked}
                className="cn-tl-key"
                data-selected={picked}
                data-interp={k.interp ?? "Cubic"}
                style={{ left: x }}
                onPointerDown={(e) => {
                  if (e.button !== 0) return;
                  e.stopPropagation();
                  e.currentTarget.parentElement?.parentElement?.setPointerCapture?.(e.pointerId);
                  const additive = e.shiftKey || e.ctrlKey || e.metaKey;
                  if (additive) {
                    const next = new Set(selection);
                    if (picked) next.delete(id);
                    else next.add(id);
                    onSelection(next);
                    return;
                  }
                  if (!picked) onSelection(new Set([id]));
                  if (onMove !== undefined) {
                    const left = e.currentTarget.parentElement?.getBoundingClientRect().left ?? 0;
                    setGesture({ kind: "move", x: e.clientX - left, dx: 0 });
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  if (!picked) onSelection(new Set([id]));
                  onKeyMenu?.(id, e.clientX, e.clientY);
                }}
              />
            );
          })}
        </div>
      ))}
      {gesture?.kind === "box" && (
        <div
          className="cn-tl-box"
          aria-hidden
          style={{
            left: Math.min(gesture.x0, gesture.x1),
            top: Math.min(gesture.y0, gesture.y1),
            width: Math.abs(gesture.x1 - gesture.x0),
            height: Math.abs(gesture.y1 - gesture.y0),
          }}
        />
      )}
    </div>
  );
}
