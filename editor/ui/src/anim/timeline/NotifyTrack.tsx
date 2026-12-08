// One notify track's lane (M20 20.6): its notifies as diamonds with their names. A notify drags
// across time and tracks and saves once, on release; it flashes when the playhead crosses it.
import { useRef, useState } from "react";

import { type EventRow, frameToPx, type TimeScale } from "./model";

/** Each lane's height in px (dragging between lanes counts in it). */
export const LANE_HEIGHT = 22;
/** A press that moves less than this is a click, not a drag. */
const DRAG_SLOP = 3;

interface Props {
  track: string;
  notifies: EventRow[];
  scale: TimeScale;
  width: number;
  selected?: { name: string; index: number } | undefined;
  /** Whether a notify fired just now (the playhead crossed it). */
  fired: (row: EventRow) => boolean;
  onSelect: (row: EventRow) => void;
  /** A drag released `dx` px and `dLanes` lanes from where it started. */
  onDrop: (row: EventRow, dx: number, dLanes: number) => void;
  onNotifyMenu: (row: EventRow, x: number, y: number) => void;
  /** A right-click on the lane at `px` (from its left edge). */
  onLaneMenu: (px: number, x: number, y: number) => void;
}

interface Drag {
  row: EventRow;
  x: number;
  y: number;
  dx: number;
  dy: number;
}

const same = (a: { name: string; index: number } | undefined, b: EventRow) =>
  a !== undefined && a.name === b.name && a.index === b.index;

export function NotifyTrack(props: Props) {
  const { track, notifies, scale, width, selected, fired, onSelect, onDrop, onNotifyMenu, onLaneMenu } = props;
  const [drag, setDrag] = useState<Drag>();
  const lane = useRef<HTMLDivElement>(null);
  return (
    <div
      ref={lane}
      role="list"
      aria-label={`Notify track ${track}`}
      className="cn-tl-lane"
      style={{ height: LANE_HEIGHT, width }}
      onContextMenu={(e) => {
        e.preventDefault();
        const left = e.currentTarget.getBoundingClientRect().left;
        onLaneMenu(e.clientX - left, e.clientX, e.clientY);
      }}
    >
      {notifies.map((row) => {
        const moving = drag !== undefined && same(drag.row, row) ? drag : undefined;
        const x = frameToPx(scale, row.frame) + (moving?.dx ?? 0);
        return (
          <div
            key={`${row.name}#${row.index}`}
            role="listitem"
            aria-label={`${row.name} at ${Number(row.frame.toFixed(3))}`}
            aria-selected={same(selected, row)}
            className="cn-tl-notify"
            data-selected={same(selected, row)}
            data-fired={fired(row)}
            data-dragging={moving !== undefined}
            title={`${row.name} · frame ${Number(row.frame.toFixed(3))}`}
            style={{ left: x, top: moving?.dy ?? 0 }}
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              e.stopPropagation();
              e.currentTarget.setPointerCapture?.(e.pointerId);
              setDrag({ row, x: e.clientX, y: e.clientY, dx: 0, dy: 0 });
            }}
            onPointerMove={(e) => {
              if (drag === undefined || !same(drag.row, row)) return;
              setDrag({ ...drag, dx: e.clientX - drag.x, dy: e.clientY - drag.y });
            }}
            onPointerUp={(e) => {
              if (drag === undefined || !same(drag.row, row)) return;
              const dx = e.clientX - drag.x;
              const dy = e.clientY - drag.y;
              setDrag(undefined);
              onSelect(row);
              if (Math.hypot(dx, dy) >= DRAG_SLOP) onDrop(row, dx, dy / LANE_HEIGHT);
            }}
            onPointerCancel={() => setDrag(undefined)}
            onContextMenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onSelect(row);
              onNotifyMenu(row, e.clientX, e.clientY);
            }}
          >
            <span className="cn-tl-diamond" />
            <span className="cn-tl-name">{row.name}</span>
          </div>
        );
      })}
    </div>
  );
}
