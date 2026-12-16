// A pose graph's canvas (M20 20.12–20.13): the palette and the cards and wires of the AnimGraph, or
// of one state's graph. Wires plug a node into a pin (a loop is refused before the engine sees it),
// a drag saves the card's place on release, and a State Machine card opens on a double-click.
import {
  Background,
  Controls,
  ReactFlow,
  type Connection,
  type Edge,
  type EdgeProps,
  type Node,
  type NodeChange,
  type ReactFlowInstance,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";

import { CLIP_DRAG } from "../anim/AssetBrowser";
import { GraphWire } from "../graph/GraphWire";
import type { EdgeData } from "../graph/model";
import { Icon } from "../icons/Icon";
import "../ui/styles";
import { AnimCard, AnimCardActions } from "./AnimCard";
import {
  type AnimGraph,
  type AnimGraphDiagnostic,
  type AnimGraphEdit,
  type CardData,
  connectEdits,
  LABELS,
  moveEdit,
  OUTPUT,
  PALETTE,
  type PoseView,
  toGraph,
  unplugEdits,
  type Variant,
} from "./graphModel";
import { LiveContext, wireWidth } from "./livePreview";

export const NODE_DRAG = "application/x-concordia-anim-node";
export { CLIP_DRAG };

/** A pose wire, as thick as the weight its node played with in the last preview. */
function PoseWire(props: EdgeProps<Edge<EdgeData>>) {
  const live = useContext(LiveContext);
  if (live === undefined || props.data === undefined) return <GraphWire {...props} />;
  return <GraphWire {...props} data={{ ...props.data, width: wireWidth(live.weights[props.source] ?? 0) }} />;
}

const nodeTypes = { anim: AnimCard };
const edgeTypes = { wire: PoseWire };
type At = Record<string, { x: number; y: number }>;
const NO_MOVES: At = {};

/** What the canvas is asked to do by the toolbar: fit the view, or find and show a card. */
export interface CanvasRequests {
  /** Fit the view after the next read (Tidy): changes each time it is asked. */
  refit: number;
  /** The Find text (cards not matching it dim). */
  find: string;
  /** Show the first card matching `find`: changes each time Enter is pressed. */
  findNext: number;
}

interface Props {
  graph: AnimGraph;
  diagnostics: readonly AnimGraphDiagnostic[];
  view: PoseView;
  /** The graph's revision: a drag's preview ends when the engine's layout has it. */
  revision: number;
  requests: CanvasRequests;
  selected: string | undefined;
  onSelect: (node: string | undefined) => void;
  apply: (edits: AnimGraphEdit[]) => void;
  onAdd: (variant: Variant, at?: { x: number; y: number }, clip?: string) => void;
  onRefused: (why: string) => void;
  onOpenMachine: (machine: string) => void;
}

export function PoseCanvas(props: Props) {
  const { graph, diagnostics, view, revision, requests, selected, onSelect, apply, onAdd, onRefused, onOpenMachine } =
    props;
  const [flow, setFlow] = useState<ReactFlowInstance<Node<CardData>>>();
  const canvas = useRef<HTMLDivElement>(null);
  const [dragging, setDragging] = useState<{ revision: number; at: At }>({ revision: 0, at: {} });
  const moved = dragging.revision === revision ? dragging.at : NO_MOVES;
  const cards = useMemo(() => toGraph(graph, diagnostics, moved, view), [graph, diagnostics, moved, view]);
  const found = requests.find.trim().toLowerCase();
  const [withSizes, onSizes] = useMeasured<Node<CardData>>();
  const nodes = useMemo(
    () =>
      withSizes(
        cards.nodes.map((n) => ({
          ...n,
          selected: n.id === selected,
          className: found !== "" && !n.data.name.toLowerCase().includes(found) ? "cn-anim-dim" : "",
        })),
      ),
    [cards, selected, found, withSizes],
  );
  useFit(flow, requests.refit, graph);
  useEffect(() => {
    if (requests.findNext === 0) return;
    const hit = cards.nodes.find((n) => n.id !== OUTPUT && n.data.name.toLowerCase().includes(found));
    if (hit === undefined) return;
    onSelect(hit.id);
    void flow?.fitView({ nodes: [{ id: hit.id }], padding: 0.6, duration: 200 });
    // Only a new Enter press searches; typing alone dims.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requests.findNext]);

  const onConnect = (c: Connection) => {
    // The pose flows source → target, whichever end the wire was drawn from.
    const plan = connectEdits(graph, c.source, c.target, c.targetHandle ?? "", view);
    if ("refused" in plan) onRefused(plan.refused);
    else apply(plan.edits);
  };
  const onNodesChange = (changes: NodeChange<Node<CardData>>[]) => {
    onSizes(changes);
    for (const c of changes) {
      if (c.type === "position" && c.position !== undefined) {
        const to = c.position;
        setDragging((d) => ({ revision, at: { ...(d.revision === revision ? d.at : {}), [c.id]: to } }));
      }
      if (c.type === "select" && c.selected) onSelect(c.id === OUTPUT ? undefined : c.id);
    }
  };
  const drop = (e: React.DragEvent) => {
    const at = flow?.screenToFlowPosition({ x: e.clientX, y: e.clientY });
    const clip = e.dataTransfer.getData(CLIP_DRAG);
    const variant = e.dataTransfer.getData(NODE_DRAG) as Variant;
    if (clip === "" && !PALETTE.some((p) => p.variant === variant)) return;
    e.preventDefault();
    if (clip !== "") onAdd("Clip", at, clip);
    else onAdd(variant, at);
  };

  return (
    <div className="cn-graph-body">
      <Palette
        items={PALETTE.map(({ variant, doc }) => ({ id: variant, label: LABELS[variant], doc }))}
        onPick={(id) => onAdd(id as Variant, viewCentre(flow, canvas.current))}
      />
      <div
        ref={canvas}
        className="cn-graph-canvas"
        aria-label={view.label === "Output Pose" ? "AnimGraph" : "State graph"}
        onDragOver={allowDrop}
        onDrop={drop}
      >
        <AnimCardActions.Provider value={{ remove: (name) => apply([{ RemoveNode: { name } }]) }}>
          <ReactFlow
            onInit={setFlow}
            fitViewOptions={{ padding: 0.2, maxZoom: 1 }}
            minZoom={0.1}
            nodes={nodes}
            edges={cards.edges}
            nodeTypes={nodeTypes}
            edgeTypes={edgeTypes}
            connectionLineStyle={{ stroke: "var(--t-pose)", strokeWidth: 2 }}
            colorMode="dark"
            fitView
            onNodesChange={onNodesChange}
            onNodeDragStop={(_, node) => node.id !== OUTPUT && apply([moveEdit(node.id, node.position)])}
            onNodeDoubleClick={(_, node) => node.data.variant === "StateMachine" && onOpenMachine(node.id)}
            onConnect={onConnect}
            onEdgesDelete={(edges: Edge[]) =>
              apply(edges.flatMap((e) => unplugEdits(graph, e.target, e.targetHandle ?? "", view)))
            }
            onPaneClick={() => onSelect(undefined)}
            deleteKeyCode={["Backspace", "Delete"]}
            onNodesDelete={(ns) =>
              apply(ns.filter((n) => n.id !== OUTPUT).map((n) => ({ RemoveNode: { name: n.id } })))
            }
          >
            <Background gap={20} size={1.6} />
            <Controls showInteractive={false} />
          </ReactFlow>
        </AnimCardActions.Provider>
      </div>
    </div>
  );
}

/** A canvas accepts palette nodes and clips from the Asset Browser. */
export function allowDrop(e: React.DragEvent) {
  const types = e.dataTransfer.types;
  if (types.includes(NODE_DRAG) || types.includes(CLIP_DRAG)) {
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  }
}

type Size = { width: number; height: number };

/** The canvas's flow, as placing a card needs it. */
interface Placer {
  screenToFlowPosition: (p: { x: number; y: number }) => { x: number; y: number };
  getNodes: () => { position: { x: number; y: number }; measured?: { width?: number; height?: number } }[];
}

/**
 * Where a palette click puts a card: near the middle of the canvas, below any card already there
 * and `gap` clear of it (a state needs room for the arrows between it and its neighbours).
 */
export function viewCentre(
  flow: Placer | undefined,
  canvas: HTMLElement | null,
  gap = 16,
): { x: number; y: number } | undefined {
  if (flow === undefined || canvas === null) return undefined;
  const r = canvas.getBoundingClientRect();
  if (r.width === 0) return undefined;
  const c = flow.screenToFlowPosition({ x: r.left + r.width / 2, y: r.top + r.height / 2 });
  const taken = flow
    .getNodes()
    .map((n) => ({ ...n.position, w: n.measured?.width ?? 200, h: n.measured?.height ?? 80 }));
  return freeSpot({ x: c.x - 90, y: c.y - 40 }, taken, gap);
}

const NEW_W = 220;
const NEW_H = 110;

/** The first spot at or below `want` where a new card overlaps none of `taken` (with a margin). */
export function freeSpot(
  want: { x: number; y: number },
  taken: readonly { x: number; y: number; w: number; h: number }[],
  gap = 16,
): { x: number; y: number } {
  const at = { ...want };
  for (let i = 0; i < 100; i++) {
    const hit = taken.find(
      (t) => at.x < t.x + t.w + gap && t.x < at.x + NEW_W + gap && at.y < t.y + t.h + gap && t.y < at.y + NEW_H + gap,
    );
    if (hit === undefined) break;
    at.y = hit.y + hit.h + gap;
  }
  return { x: Math.round(at.x), y: Math.round(at.y) };
}

/**
 * Cards keep their measured size when their objects are rebuilt (each read, each selection):
 * React Flow hides a node it hasn't measured, so without it a card blinks out for a frame and a
 * double-click's second click lands on the pane.
 */
export function useMeasured<T extends Node>(): [(nodes: T[]) => T[], (changes: NodeChange<T>[]) => void] {
  const [sizes, setSizes] = useState<Record<string, Size>>({});
  const withSizes = useCallback(
    (nodes: T[]) => nodes.map((n) => (sizes[n.id] === undefined ? n : { ...n, measured: sizes[n.id] })),
    [sizes],
  );
  const onSizes = useCallback((changes: NodeChange<T>[]) => {
    const measured = changes.flatMap((c) =>
      c.type === "dimensions" && c.dimensions !== undefined ? [[c.id, c.dimensions] as const] : [],
    );
    if (measured.length > 0) setSizes((s) => ({ ...s, ...Object.fromEntries(measured) }));
  }, []);
  return [withSizes, onSizes];
}

/** Fits the view once the graph read after a Tidy (`refit` changed) arrives. */
export function useFit(
  flow: { fitView: (o: { padding: number; duration: number; maxZoom: number }) => unknown } | undefined,
  refit: number,
  graph: AnimGraph,
) {
  const done = useRef(refit);
  useEffect(() => {
    if (refit === done.current || flow === undefined) return;
    done.current = refit;
    requestAnimationFrame(() => void flow.fitView({ padding: 0.2, duration: 200, maxZoom: 1 }));
    // The graph read back after the Tidy is what triggers the fit.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [graph, flow]);
}

/** The palette: drag an item onto the canvas, or click it to add it. */
export function Palette({
  items,
  onPick,
}: {
  items: { id: string; label: string; doc: string }[];
  onPick: (id: string) => void;
}) {
  return (
    <div className="cn-graph-palette">
      <div className="cn-graph-palette-hint">Drag a node onto the graph</div>
      <ul role="listbox" aria-label="Anim nodes" className="cn-graph-options">
        {items.map(({ id, label, doc }) => (
          <li
            key={id}
            role="option"
            aria-selected={false}
            title={doc}
            className="cn-graph-option"
            data-effect="edge"
            draggable
            onDragStart={(e) => {
              e.dataTransfer.setData(NODE_DRAG, id);
              e.dataTransfer.effectAllowed = "copy";
            }}
            onClick={() => onPick(id)}
          >
            <Icon name="grip" size={14} />
            <span>{label}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}
