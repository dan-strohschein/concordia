// A number field whose label drags: dragging the label left or right changes the value live
// (`onLive` each move) and commits once on release; typing commits on Enter or blur.
import { useRef } from "react";

import { DraftField } from "./Field";
import "./styles";

interface Props {
  /** The field's accessible name. */
  label: string;
  /** The drag handle's text (an axis letter, say). */
  handle: string;
  value: number | undefined;
  /** Change per pixel dragged. */
  step: number;
  format: (n: number) => string;
  onLive: (value: number) => void;
  onCommit: (value: number) => void;
}

/** Parses a finite number, or `undefined`. */
export const parseFinite = (text: string): number | undefined => {
  const n = Number(text);
  return text.trim() !== "" && Number.isFinite(n) ? n : undefined;
};

export function DragNumber({ label, handle, value, step, format, onLive, onCommit }: Props) {
  const drag = useRef<{ x: number; from: number; last: number } | undefined>(undefined);
  return (
    <span className="cn-dragnum">
      <span
        className="cn-dragnum-handle"
        role="slider"
        aria-label={`Drag ${label}`}
        aria-valuenow={value}
        title="Drag to change"
        onPointerDown={(e) => {
          if (value === undefined) return;
          e.currentTarget.setPointerCapture?.(e.pointerId);
          drag.current = { x: e.clientX, from: value, last: value };
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (d === undefined) return;
          d.last = d.from + (e.clientX - d.x) * step;
          onLive(d.last);
        }}
        onPointerUp={() => {
          const d = drag.current;
          drag.current = undefined;
          if (d !== undefined && d.last !== d.from) onCommit(d.last);
        }}
      >
        {handle}
      </span>
      <DraftField
        label={label}
        shown={value === undefined ? "" : format(value)}
        parse={parseFinite}
        onCommit={(n) => onCommit(n as number)}
      />
    </span>
  );
}
