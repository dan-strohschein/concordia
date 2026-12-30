// A score curve and its settings (M23b 23b.3): how a number becomes a score from 0 to 1. The engine
// samples it (`ai.curve_sample`), saved or being dragged; nothing here works a curve out.
import { useMemo, useState } from "react";

import type { EditorSession } from "../engine/session";
import { useLatest } from "../engine/useLatest";
import { Button } from "../ui/Button";
import { number } from "./values";
import { ValueField } from "./ValueField";

export type Points = [number, number][];
/** A curve as `ai.Curve` writes it: `{ Linear: { slope: 1, intercept: 0 } }`. */
export type Curve = Record<string, Record<string, number | Points>>;
/** What to draw: a query's curve, or a brain's curve node. */
export type CurveSource = { curve: Curve } | { node: { op: string; inputs: Record<string, unknown> } };

export const SHAPES: Record<string, { words: string; start: Record<string, number | Points> }> = {
  Linear: { words: "straight line", start: { slope: 1, intercept: 0 } },
  Polynomial: { words: "bend", start: { exponent: 2, slope: 1, x_shift: 0, y_shift: 0 } },
  Logistic: { words: "S-shape", start: { steepness: 10, midpoint: 0.5 } },
  Logit: { words: "steep at both ends", start: { scale: 0.1 } },
  Piecewise: {
    words: "points",
    start: {
      points: [
        [0, 0],
        [1, 1],
      ],
    },
  },
};
const LABELS: Record<string, string> = {
  slope: "Slope",
  intercept: "Value at 0",
  exponent: "Bend",
  x_shift: "Move right",
  y_shift: "Move up",
  steepness: "Steepness",
  midpoint: "Middle",
  scale: "Scale",
};
const [WIDTH, HEIGHT, PAD] = [220, 110, 8];
const STEPS = Array.from({ length: 65 }, (_, i) => i / 64);
const px = (x: number) => PAD + x * (WIDTH - 2 * PAD);
const py = (y: number) => HEIGHT - PAD - y * (HEIGHT - 2 * PAD);
const clamp = (n: number, low: number, high: number) => Math.min(high, Math.max(low, n));
const hundredth = (n: number) => Math.round(n * 100) / 100;

/** The points with point `i` at `to`, kept between its neighbours. */
export function movePoint(points: Points, i: number, to: [number, number]): Points {
  const x = clamp(hundredth(to[0]), points[i - 1]?.[0] ?? 0, points[i + 1]?.[0] ?? 1);
  return points.map((p, at) => (at === i ? [x, clamp(hundredth(to[1]), 0, 1)] : p));
}

/** The points with one more at `at`. */
export const addPoint = (points: Points, at: [number, number]): Points =>
  [...points, [clamp(hundredth(at[0]), 0, 1), clamp(hundredth(at[1]), 0, 1)] as [number, number]].sort(
    (a, b) => a[0] - b[0],
  );

interface Props {
  session: EditorSession;
  label: string;
  source: CurveSource;
  /** Absent: only to look at. */
  onChange?: ((curve: Curve) => void) | undefined;
}

export function ScoreCurve({ session, label, source, onChange }: Props) {
  const [drag, setDrag] = useState<{ i: number; from: Points; points: Points }>();
  const [picked, setPicked] = useState<number>();
  const shown: CurveSource = drag === undefined ? source : { curve: { Piecewise: { points: drag.points } } };
  const { answer } = useLatest<{ curve: Curve; values: number[] }>(session, "ai.curve_sample", { ...shown, at: STEPS });
  const [good, setGood] = useState(answer?.result);
  if (answer?.result !== undefined && answer.result !== good) setGood(answer.result);
  const path = useMemo(
    () => (good?.values ?? []).map((y, i) => `${i === 0 ? "M" : "L"}${px(STEPS[i] ?? 0)},${py(y)}`).join(" "),
    [good],
  );
  if (good === undefined) return <p className="cn-brain-kind">{answer?.error ?? "Drawing…"}</p>;
  const [shape, settings] = Object.entries(good.curve)[0] ?? ["", {}];
  const points = drag?.points ?? (settings["points"] as Points | undefined);
  const where = (e: React.MouseEvent): [number, number] => {
    const box = (e.currentTarget as Element).closest("svg")?.getBoundingClientRect();
    const [w, h] = [box?.width || WIDTH, box?.height || HEIGHT];
    const x = ((e.clientX - (box?.left ?? 0)) / w) * WIDTH;
    const y = ((e.clientY - (box?.top ?? 0)) / h) * HEIGHT;
    return [(x - PAD) / (WIDTH - 2 * PAD), (HEIGHT - PAD - y) / (HEIGHT - 2 * PAD)];
  };
  const setPoints = (next: Points) => onChange?.({ Piecewise: { points: next } });
  const remove = (i: number) => {
    if (points === undefined || points.length < 2) return;
    setPicked(undefined);
    setPoints(points.filter((_, at) => at !== i));
  };
  const nudge = (i: number, e: React.KeyboardEvent) => {
    const by = { ArrowLeft: [-0.05, 0], ArrowRight: [0.05, 0], ArrowUp: [0, 0.05], ArrowDown: [0, -0.05] }[e.key];
    const at = points?.[i];
    if (points === undefined || at === undefined) return;
    if (e.key === "Delete" || e.key === "Backspace") remove(i);
    else if (by !== undefined) setPoints(movePoint(points, i, [at[0] + (by[0] ?? 0), at[1] + (by[1] ?? 0)]));
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  return (
    <div className="cn-score" role="group" aria-label={label}>
      <svg
        viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
        role="img"
        aria-label={`Curve of ${label}`}
        onDoubleClick={(e) => points !== undefined && onChange !== undefined && setPoints(addPoint(points, where(e)))}
        onPointerMove={(e) => {
          if (drag !== undefined) setDrag({ ...drag, points: movePoint(drag.points, drag.i, where(e)) });
        }}
        onPointerUp={() => {
          if (drag === undefined) return;
          setDrag(undefined);
          if (JSON.stringify(drag.points) !== JSON.stringify(drag.from)) setPoints(drag.points);
        }}
      >
        <path className="cn-score-frame" d={`M${px(0)},${py(1)}V${py(0)}H${px(1)}`} />
        <path className="cn-score-line" d={path} />
        {points?.map(([x, y], i) => (
          <circle
            key={i}
            className="cn-score-point"
            data-selected={picked === i}
            cx={px(clamp(x, 0, 1))}
            cy={py(clamp(y, 0, 1))}
            r={5}
            {...(onChange === undefined
              ? {}
              : {
                  tabIndex: 0,
                  role: "button",
                  "aria-label": `Point ${i + 1} at ${hundredth(x)}, ${hundredth(y)}`,
                  onFocus: () => setPicked(i),
                  onKeyDown: (e: React.KeyboardEvent) => nudge(i, e),
                  onPointerDown: (e: React.PointerEvent) => {
                    e.currentTarget.closest("svg")?.setPointerCapture?.(e.pointerId);
                    setPicked(i);
                    setDrag({ i, from: points, points });
                  },
                })}
          />
        ))}
      </svg>
      {onChange !== undefined && (
        <>
          <label className="cn-brain-field">
            <span>Shape</span>
            <select
              className="cn-field"
              value={shape}
              onChange={(e) => onChange({ [e.target.value]: SHAPES[e.target.value]?.start ?? {} })}
            >
              {Object.entries(SHAPES).map(([name, { words }]) => (
                <option key={name} value={name}>
                  {words}
                </option>
              ))}
            </select>
          </label>
          {Object.entries(settings)
            .filter(([name]) => name !== "points")
            .map(([name, value]) => (
              <div key={name} className="cn-brain-field">
                <span>{LABELS[name] ?? name}</span>
                <ValueField
                  label={`${LABELS[name] ?? name} of ${label}`}
                  kind={number}
                  value={value}
                  onCommit={(v) => onChange({ [shape]: { ...settings, [name]: v as number } })}
                />
              </div>
            ))}
          {points !== undefined && (
            <p className="cn-brain-kind">
              Double-click to add a point.{" "}
              {picked !== undefined && points.length > 1 && (
                <Button onClick={() => remove(picked)}>Remove point {picked + 1}</Button>
              )}
            </p>
          )}
        </>
      )}
    </div>
  );
}
