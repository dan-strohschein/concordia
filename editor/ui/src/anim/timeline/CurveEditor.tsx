// The curve editor (M20 20.7): one channel's curve as the engine samples it (`anim.curve_sample`,
// one request in flight, the latest keys winning), its keys and, for the selected Cubic keys,
// tangent handles. Drag a key to change its frame and value, drag a handle to set its slope; the
// key menu sets interpolation and tangent mode. Each gesture saves once, on release.
import { useEffect, useMemo, useRef, useState } from "react";

import type { EditorSession } from "../../engine/session";
import { type Menu, MenuList, useDismiss } from "../../ui/Menu";
import {
  fitValues,
  handleOffsets,
  type Interp,
  type Key,
  type KeyGroup,
  keyId,
  type KeyId,
  sampleFrames,
  setKeyEdits,
  shapeEdits,
  slopeOf,
  type Tangent,
  type ValueAxis,
  valueToY,
  yToValue,
} from "./keys";
import { type ClipEdit, frameToPx, snapFrame, type TimeScale } from "./model";

/** How far either side of a key its slopes are measured, in frames. */
const SLOPE_EPS = 1e-3;
/** A press that moves less than this is a click. */
const SLOP = 3;

interface Props {
  session: EditorSession;
  on: KeyGroup;
  channel: string;
  keys: Key[];
  scale: TimeScale;
  width: number;
  height: number;
  frames: number;
  playhead: number;
  readOnly: boolean;
  selection: ReadonlySet<KeyId>;
  onSelection: (selection: Set<KeyId>) => void;
  onEdit: (edits: ClipEdit[]) => void;
}

type Drag =
  | { kind: "key"; key: Key; x: number; y: number; dx: number; dy: number }
  | { kind: "handle"; key: Key; side: 1 | -1; dx: number; dy: number };

/** The curve's values at `frames` from the engine, the latest request winning. */
export function useCurveSamples(session: EditorSession, keys: Key[], frames: number[]): number[] | undefined {
  const [values, setValues] = useState<{ for: string; values: number[] }>();
  const busy = useRef(false);
  const next = useRef<{ keys: Key[]; frames: number[]; tag: string }>(undefined);
  const tag = JSON.stringify([keys, frames.length, frames[0], frames.at(-1)]);
  useEffect(() => {
    next.current = { keys, frames, tag };
    const pump = () => {
      const job = next.current;
      if (busy.current || job === undefined) return;
      next.current = undefined;
      busy.current = true;
      session
        .call<{ values: number[] }>("anim.curve_sample", { keys: job.keys, frames: job.frames })
        .then(
          (r) => setValues({ for: job.tag, values: r.values }),
          () => undefined,
        )
        .finally(() => {
          busy.current = false;
          pump();
        });
    };
    if (keys.length > 0) pump();
  }, [session, keys, frames, tag]);
  // While new samples are on their way, the last ones stay drawn when they line up.
  return values !== undefined && (values.for === tag || values.values.length === frames.length)
    ? values.values
    : undefined;
}

export function CurveEditor(props: Props) {
  const { session, on, channel, keys, scale, width, height, frames, playhead, readOnly } = props;
  const { selection, onSelection, onEdit } = props;
  const [drag, setDrag] = useState<Drag>();
  const [menu, setMenu] = useState<{ key: Key; x: number; y: number }>();
  const menuRoot = useRef<HTMLDivElement>(null);
  useDismiss(menuRoot, menu !== undefined, () => setMenu(undefined));

  // The value axis fits the saved curve; a gesture freezes it so nothing rescales under the cursor.
  const [frozen, setFrozen] = useState<ValueAxis>();
  // Draft keys while dragging, so the curve follows the gesture.
  const shown = useMemo(
    () => (frozen === undefined ? keys : draftKeys(keys, drag, scale, frozen, frames)),
    [keys, drag, scale, frozen, frames],
  );
  const along = useMemo(() => sampleFrames(scale, width, frames), [scale, width, frames]);
  const probes = useMemo(() => keys.flatMap((k) => [k.frame - SLOPE_EPS, k.frame, k.frame + SLOPE_EPS]), [keys]);
  const asked = useMemo(() => [...along, ...probes], [along, probes]);
  const values = useCurveSamples(session, shown, asked);
  const curve = values?.slice(0, along.length);
  const fitted = useMemo(
    () => fitValues([...keys.map((k) => k.value), ...(curve ?? [])], height),
    [keys, curve, height],
  );
  const axis = frozen ?? fitted;
  const begin = (d: Drag) => {
    setFrozen(axis);
    setDrag(d);
  };
  const end = () => {
    setFrozen(undefined);
    setDrag(undefined);
  };
  const slopes = (i: number): [number, number] => {
    const base = along.length + i * 3;
    const [before, at, after] = [values?.[base], values?.[base + 1], values?.[base + 2]];
    if (before === undefined || at === undefined || after === undefined) return [0, 0];
    return [(at - before) / SLOPE_EPS, (after - at) / SLOPE_EPS];
  };

  const path =
    curve === undefined
      ? ""
      : curve
          .map(
            (v, i) =>
              `${i === 0 ? "M" : "L"}${frameToPx(scale, along[i] ?? 0).toFixed(1)},${valueToY(axis, v).toFixed(1)}`,
          )
          .join(" ");
  const point = (e: React.PointerEvent) => {
    const r = (e.currentTarget as Element).closest("svg")?.getBoundingClientRect();
    return { x: e.clientX - (r?.left ?? 0), y: e.clientY - (r?.top ?? 0) };
  };

  const release = () => {
    const d = drag;
    end();
    if (d === undefined || Math.hypot(d.dx, d.dy) < SLOP) return;
    if (d.kind === "key") {
      const moved = draftKey(d.key, d, scale, axis, frames);
      const edits: ClipEdit[] = [];
      if (moved.frame !== d.key.frame) {
        edits.push({ DeleteKeys: { on, channel, frames: [d.key.frame] } });
        onSelection(new Set([keyId(channel, moved.frame)]));
      }
      onEdit([...edits, ...setKeyEdits(on, channel, [moved])]);
    } else {
      const slope = slopeOf(d.dx, d.dy, scale, axis);
      onEdit(shapeEdits(on, [keyId(channel, d.key.frame)], { tangent: { User: [slope, slope] } }));
    }
  };

  const keyMenu = (k: Key, i: number): Menu["items"] => {
    const id = [keyId(channel, k.frame)];
    const picked = selection.has(id[0] as string) ? [...selection] : id;
    const interp = (to: Interp) => ({
      label: to === "Cubic" ? "Cubic (smooth)" : to,
      checked: (k.interp ?? "Cubic") === to,
      run: () => onEdit(shapeEdits(on, picked, { interp: to })),
    });
    const tangent = (label: string, to: Tangent) => ({
      label,
      checked: tangentName(k.tangent) === tangentName(to),
      run: () => onEdit(shapeEdits(on, picked, { tangent: to })),
    });
    const [, out] = slopes(i);
    return [
      interp("Constant"),
      interp("Linear"),
      interp("Cubic"),
      "separator",
      tangent("Auto Tangent", "Auto"),
      tangent("Flat Tangent", "Flat"),
      tangent("User Tangent", { User: [out, out] }),
      "separator",
      { label: "Delete", shortcut: "Del", run: () => onEdit([{ DeleteKeys: { on, channel, frames: [k.frame] } }]) },
    ];
  };

  const head = frameToPx(scale, playhead);
  return (
    <div className="cn-curve" style={{ height }}>
      <svg
        role="img"
        aria-label={`Curve ${channel}`}
        width={width}
        height={height}
        onPointerMove={(e) => {
          if (drag === undefined) return;
          const { x, y } = point(e);
          if (drag.kind === "key") setDrag({ ...drag, dx: x - drag.x, dy: y - drag.y });
          else {
            const kx = frameToPx(scale, drag.key.frame);
            const ky = valueToY(axis, drag.key.value);
            setDrag({ ...drag, dx: x - kx, dy: y - ky });
          }
        }}
        onPointerUp={release}
        onPointerCancel={end}
        onPointerDown={(e) => {
          if (e.target === e.currentTarget) onSelection(new Set());
        }}
      >
        <line className="cn-curve-zero" x1={0} x2={width} y1={valueToY(axis, 0)} y2={valueToY(axis, 0)} />
        <path className="cn-curve-line" d={path} data-testid="curve-path" />
        <line className="cn-curve-playhead" x1={head} x2={head} y1={0} y2={height} />
        {shown.map((k, i) => {
          const id = keyId(channel, k.frame);
          const picked = selection.has(id) || (drag !== undefined && drag.key.frame === keys[i]?.frame);
          const x = frameToPx(scale, k.frame);
          const y = valueToY(axis, k.value);
          const [inSlope, outSlope] = slopes(i);
          const handles =
            picked && !readOnly && (k.interp ?? "Cubic") === "Cubic" && drag?.kind !== "key"
              ? ([
                  [-1, handleOffsets(inSlope, scale, axis)],
                  [1, handleOffsets(outSlope, scale, axis)],
                ] as const)
              : [];
          return (
            <g key={id}>
              {handles.map(([side, o]) => {
                const held = drag?.kind === "handle" && drag.key.frame === k.frame && drag.side === side;
                const hx = x + (held ? drag.dx : side * o.dx);
                const hy = y + (held ? drag.dy : side * o.dy);
                return (
                  <g key={side}>
                    <line className="cn-curve-handle-line" x1={x} y1={y} x2={hx} y2={hy} />
                    <circle
                      role="button"
                      aria-label={`${side < 0 ? "In" : "Out"} tangent of ${channel} at ${k.frame}`}
                      className="cn-curve-handle"
                      cx={hx}
                      cy={hy}
                      r={4}
                      onPointerDown={(e) => {
                        if (e.button !== 0) return;
                        e.stopPropagation();
                        e.currentTarget.closest("svg")?.setPointerCapture?.(e.pointerId);
                        begin({ kind: "handle", key: k, side, dx: side * o.dx, dy: side * o.dy });
                      }}
                    />
                  </g>
                );
              })}
              <rect
                role="button"
                aria-label={`Key ${channel} at ${k.frame}`}
                aria-pressed={picked}
                className="cn-curve-key"
                data-selected={picked}
                x={x - 4}
                y={y - 4}
                width={8}
                height={8}
                onPointerDown={(e) => {
                  if (e.button !== 0) return;
                  e.stopPropagation();
                  onSelection(e.shiftKey ? new Set([...selection, id]) : new Set([id]));
                  if (readOnly) return;
                  e.currentTarget.closest("svg")?.setPointerCapture?.(e.pointerId);
                  const { x: px, y: py } = point(e);
                  begin({ kind: "key", key: keys[i] ?? k, x: px, y: py, dx: 0, dy: 0 });
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  if (readOnly) return;
                  setMenu({ key: k, x: e.clientX, y: e.clientY });
                }}
              />
            </g>
          );
        })}
      </svg>
      <span className="cn-curve-range" aria-hidden>
        {Number(axis.max.toFixed(2))} … {Number(axis.min.toFixed(2))}
      </span>
      {menu !== undefined && (
        <div ref={menuRoot}>
          <MenuList
            label="Key"
            items={keyMenu(
              menu.key,
              Math.max(
                keys.findIndex((k) => k.frame === menu.key.frame),
                0,
              ),
            )}
            style={{ position: "fixed", left: menu.x, top: menu.y }}
            onDone={() => setMenu(undefined)}
          />
        </div>
      )}
    </div>
  );
}

const tangentName = (t: Tangent | undefined): string => (t === undefined ? "Auto" : typeof t === "string" ? t : "User");

/** The key a key drag would save: whole frames inside the clip, the value under the cursor. */
function draftKey(k: Key, d: { dx: number; dy: number }, scale: TimeScale, axis: ValueAxis, frames: number): Key {
  const frame = snapFrame(k.frame + d.dx / scale.pxPerFrame, frames);
  const value = yToValue(axis, valueToY(axis, k.value) + d.dy);
  return { ...k, frame, value: Number(value.toPrecision(6)) };
}

/** The keys as the gesture would leave them. */
function draftKeys(keys: Key[], drag: Drag | undefined, scale: TimeScale, axis: ValueAxis, frames: number): Key[] {
  if (drag === undefined || drag.kind !== "key" || Math.hypot(drag.dx, drag.dy) < SLOP) return keys;
  const moved = draftKey(drag.key, drag, scale, axis, frames);
  return keys
    .filter((k) => k.frame !== drag.key.frame && k.frame !== moved.frame)
    .concat(moved)
    .sort((a, b) => a.frame - b.frame);
}
