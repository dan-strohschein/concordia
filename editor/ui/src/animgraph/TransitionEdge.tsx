// A transition's arrow (M20 20.13): drawn between the two states' edges (not fixed handles), each
// lane of arrows joining the same states set apart, with a round rule icon in the middle that
// selects it (Unreal's transition rule node).
import { EdgeLabelRenderer, useInternalNode, type Edge, type EdgeProps, type InternalNode } from "@xyflow/react";
import { useContext } from "react";

import { Icon } from "../icons/Icon";
import type { TransitionData } from "./machineModel";
import { LiveContext } from "./livePreview";
import { MachineActions } from "./StateCard";

type Point = { x: number; y: number };

/** A node's centre and half size. */
function box(n: InternalNode): { c: Point; w: number; h: number } {
  const w = (n.measured.width ?? 0) / 2;
  const h = (n.measured.height ?? 0) / 2;
  return { c: { x: n.internals.positionAbsolute.x + w, y: n.internals.positionAbsolute.y + h }, w, h };
}

/** Where the line from the box's centre towards `to` leaves the box. */
function rim(b: { c: Point; w: number; h: number }, to: Point): Point {
  const dx = to.x - b.c.x;
  const dy = to.y - b.c.y;
  if (dx === 0 && dy === 0) return b.c;
  const t = Math.min(dx === 0 ? Infinity : b.w / Math.abs(dx), dy === 0 ? Infinity : b.h / Math.abs(dy));
  return { x: b.c.x + dx * t, y: b.c.y + dy * t };
}

/** The arrow's ends: rim to rim, shifted to its lane's side (so A→B and B→A sit apart). */
export function arrowEnds(
  from: { c: Point; w: number; h: number },
  to: { c: Point; w: number; h: number },
  lane: number,
) {
  const dx = to.c.x - from.c.x;
  const dy = to.c.y - from.c.y;
  const len = Math.hypot(dx, dy) || 1;
  const shift = lane < 0 ? 0 : 7 + lane * 12;
  const n = { x: (-dy / len) * shift, y: (dx / len) * shift };
  const a = rim(from, { x: to.c.x + n.x, y: to.c.y + n.y });
  const b = rim(to, { x: from.c.x + n.x, y: from.c.y + n.y });
  return { a: { x: a.x + n.x, y: a.y + n.y }, b: { x: b.x + n.x, y: b.y + n.y }, dir: { x: dx / len, y: dy / len } };
}

export function TransitionEdge({ id, source, target, data, selected }: EdgeProps<Edge<TransitionData>>) {
  const { select } = useContext(MachineActions);
  const report = useContext(LiveContext)?.nodes[data?.machine ?? ""];
  const s = useInternalNode(source);
  const t = useInternalNode(target);
  if (s === undefined || t === undefined || data === undefined) return null;
  const entry = data.index < 0;
  const { a, b, dir } = arrowEnds(box(s), box(t), entry ? -1 : data.lane);
  const head = 9;
  const tip = b;
  const back = { x: tip.x - dir.x * head, y: tip.y - dir.y * head };
  const wing = { x: -dir.y * head * 0.55, y: dir.x * head * 0.55 };
  const mid = { x: (a.x + back.x) / 2, y: (a.y + back.y) / 2 };
  // The cross-fade this transition is running in the last preview, as far as it has got.
  const progress = !entry && report?.via === data.index && report.progress != null ? report.progress : undefined;
  const reached =
    progress === undefined ? undefined : { x: a.x + (back.x - a.x) * progress, y: a.y + (back.y - a.y) * progress };
  return (
    <>
      <path
        id={id}
        className="react-flow__edge-path cn-transition"
        data-selected={selected === true}
        data-problem={data.problem}
        d={`M ${a.x} ${a.y} L ${back.x} ${back.y}`}
      />
      {reached !== undefined && (
        <path className="cn-transition-progress" d={`M ${a.x} ${a.y} L ${reached.x} ${reached.y}`} />
      )}
      <path
        className="react-flow__edge-interaction"
        d={`M ${a.x} ${a.y} L ${back.x} ${back.y}`}
        fill="none"
        strokeOpacity={0}
        strokeWidth={16}
      />
      <polygon
        className="cn-transition-head"
        data-selected={selected === true}
        points={`${tip.x},${tip.y} ${back.x + wing.x},${back.y + wing.y} ${back.x - wing.x},${back.y - wing.y}`}
      />
      {!entry && (
        <EdgeLabelRenderer>
          <button
            className="nodrag nopan cn-transition-rule"
            data-selected={selected === true}
            data-problem={data.problem}
            data-live={progress !== undefined}
            aria-label={`transition ${source} to ${target}`}
            title={data.rule === "" ? `${source} → ${target}` : `${source} → ${target}: ${data.rule}`}
            style={{ transform: `translate(-50%, -50%) translate(${mid.x}px, ${mid.y}px)` }}
            onClick={() => select(data.index)}
          >
            <Icon name="blend" size={10} />
          </button>
        </EdgeLabelRenderer>
      )}
    </>
  );
}
