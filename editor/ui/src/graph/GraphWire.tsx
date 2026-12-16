// One wire in the graph panel, coloured by the type it carries: the output pin's type colour at
// one end and the input pin's at the other (they differ only where a generic pin converts).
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
          <stop offset="0%" style={{ stopColor: `var(--t-${data?.from ?? "generic"})` }} />
          <stop offset="100%" style={{ stopColor: `var(--t-${data?.to ?? "generic"})` }} />
        </linearGradient>
      </defs>
      <BaseEdge
        id={id}
        path={path}
        className="cn-wire"
        data-exec={exec}
        data-selected={selected === true}
        style={{ stroke: `url(#${gradient})`, strokeWidth: data?.width ?? 2 }}
      />
    </>
  );
}
