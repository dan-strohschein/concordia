// One wire in the graph panel: ember where it leaves an output, sky where it reaches an input, so
// its direction reads at a glance; execution wires are thicker and carry flowing light.
import { BaseEdge, getBezierPath, type Edge, type EdgeProps } from "@xyflow/react";

import type { EdgeData } from "./model";

/** An SVG id from an edge id (which holds `:` and `>`). */
export const gradientId = (edgeId: string) => `cn-wire-${edgeId.replace(/[^A-Za-z0-9_-]/g, "_")}`;

export function GraphWire({
  id,
  sourceX,
  sourceY,
  targetX,
  targetY,
  sourcePosition,
  targetPosition,
  data,
  selected,
}: EdgeProps<Edge<EdgeData>>) {
  const [path] = getBezierPath({ sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition });
  const gradient = gradientId(id);
  const exec = data?.exec === true;
  return (
    <>
      <defs>
        <linearGradient
          id={gradient}
          gradientUnits="userSpaceOnUse"
          x1={sourceX}
          y1={sourceY}
          x2={targetX}
          y2={targetY}
        >
          <stop offset="0%" style={{ stopColor: "var(--p-out)" }} />
          <stop offset="100%" style={{ stopColor: "var(--p-in)" }} />
        </linearGradient>
      </defs>
      <BaseEdge
        id={id}
        path={path}
        className="cn-wire"
        data-exec={exec}
        data-selected={selected === true}
        style={{ stroke: `url(#${gradient})`, strokeWidth: exec ? 3 : 2 }}
      />
      {exec && <path d={path} className="cn-wire-flow" aria-hidden="true" />}
    </>
  );
}
