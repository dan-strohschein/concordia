// A State Machine's canvas (M20 20.13, ADR-0422): Entry, the states and the transitions between
// them. Drag from a state's rim to another state for a transition, from Entry to a state to start
// there; double-click a state to open its graph; drop a clip to make a state that plays it.
import {
  Background,
  ConnectionMode,
  Controls,
  ReactFlow,
  type Connection,
  type Edge,
  type Node,
  type NodeChange,
  type ReactFlowInstance,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { useEffect, useMemo, useRef, useState } from "react";

import "../ui/styles";
import type { AnimGraph, AnimGraphDiagnostic, AnimGraphEdit } from "./graphModel";
import {
  ENTRY,
  linkEdits,
  moveStateEdit,
  removeStateEdits,
  removeTransitionEdits,
  type StateData,
  toMachineGraph,
  type TransitionData,
} from "./machineModel";
import {
  allowDrop,
  type CanvasRequests,
  CLIP_DRAG,
  NODE_DRAG,
  Palette,
  useFit,
  useMeasured,
  viewCentre,
} from "./PoseCanvas";
import { EntryCard, MachineActions, StateCard } from "./StateCard";
import { TransitionEdge } from "./TransitionEdge";

const nodeTypes = { state: StateCard, entry: EntryCard };
const edgeTypes = { transition: TransitionEdge };
type At = Record<string, { x: number; y: number }>;
const NO_MOVES: At = {};
const STATE = "State";
/** Room kept around a new state, for the arrows to and from it. */
const STATE_GAP = 80;

/** What is selected in a machine: a state or a transition (by index). */
export type MachinePick = { state: string } | { transition: number } | undefined;

interface Props {
  graph: AnimGraph;
  machine: string;
  diagnostics: readonly AnimGraphDiagnostic[];
  revision: number;
  requests: CanvasRequests;
  selected: MachinePick;
  onSelect: (pick: MachinePick) => void;
  apply: (edits: AnimGraphEdit[]) => void;
  /** Adds a state where it was dropped (playing `clip`'s new Sequence Player, if given). */
  onAddState: (at?: { x: number; y: number }, clip?: string) => void;
  onRefused: (why: string) => void;
  onOpenState: (state: string) => void;
}

export function MachineCanvas(props: Props) {
  const {
    graph,
    machine,
    diagnostics,
    revision,
    requests,
    selected,
    onSelect,
    apply,
    onAddState,
    onRefused,
    onOpenState,
  } = props;
  const [flow, setFlow] = useState<ReactFlowInstance<Node<StateData>, Edge<TransitionData>>>();
  const canvas = useRef<HTMLDivElement>(null);
  const [dragging, setDragging] = useState<{ revision: number; at: At }>({ revision: 0, at: {} });
  const moved = dragging.revision === revision ? dragging.at : NO_MOVES;
  const parts = useMemo(() => toMachineGraph(graph, machine, diagnostics, moved), [graph, machine, diagnostics, moved]);
  const found = requests.find.trim().toLowerCase();
  const pickedState = selected !== undefined && "state" in selected ? selected.state : undefined;
  const pickedTransition = selected !== undefined && "transition" in selected ? selected.transition : undefined;
  const [withSizes, onSizes] = useMeasured<Node<StateData>>();
  const nodes = useMemo(
    () =>
      withSizes(
        parts.nodes.map((n) => ({
          ...n,
          selected: n.id === pickedState,
          className: found !== "" && !n.data.name.toLowerCase().includes(found) ? "cn-anim-dim" : "",
        })),
      ),
    [parts, pickedState, found, withSizes],
  );
  const edges = useMemo(
    () => parts.edges.map((e) => ({ ...e, selected: e.data !== undefined && e.data.index === pickedTransition })),
    [parts, pickedTransition],
  );
  useFit(flow, requests.refit, graph);
  useEffect(() => {
    if (requests.findNext === 0) return;
    const hit = parts.nodes.find((n) => n.id !== ENTRY && n.data.name.toLowerCase().includes(found));
    if (hit === undefined) return;
    onSelect({ state: hit.id });
    void flow?.fitView({ nodes: [{ id: hit.id }], padding: 0.6, duration: 200 });
    // Only a new Enter press searches; typing alone dims.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requests.findNext]);

  const onConnect = (c: Connection) => {
    const plan = linkEdits(graph, machine, c.source, c.target);
    if ("refused" in plan) onRefused(plan.refused);
    else apply(plan.edits);
  };
  const onNodesChange = (changes: NodeChange<Node<StateData>>[]) => {
    onSizes(changes);
    for (const c of changes) {
      if (c.type === "position" && c.position !== undefined && c.id !== ENTRY) {
        const to = c.position;
        setDragging((d) => ({ revision, at: { ...(d.revision === revision ? d.at : {}), [c.id]: to } }));
      }
      if (c.type === "select" && c.selected) onSelect(c.id === ENTRY ? undefined : { state: c.id });
    }
  };
  const drop = (e: React.DragEvent) => {
    const at = flow?.screenToFlowPosition({ x: e.clientX, y: e.clientY });
    const clip = e.dataTransfer.getData(CLIP_DRAG);
    if (clip === "" && e.dataTransfer.getData(NODE_DRAG) !== STATE) return;
    e.preventDefault();
    onAddState(at, clip === "" ? undefined : clip);
  };

  return (
    <div className="cn-graph-body">
      <Palette
        items={[{ id: STATE, label: "State", doc: "A state: it plays a pose graph until a transition leaves it." }]}
        onPick={() => onAddState(viewCentre(flow, canvas.current, STATE_GAP))}
      />
      <div
        ref={canvas}
        className="cn-graph-canvas cn-machine-canvas"
        aria-label={`State machine ${machine}`}
        onDragOver={allowDrop}
        onDrop={drop}
      >
        <MachineActions.Provider
          value={{
            open: onOpenState,
            remove: (state) => apply(removeStateEdits(graph, machine, state)),
            select: (transition) => onSelect({ transition }),
          }}
        >
          <ReactFlow
            onInit={setFlow}
            fitViewOptions={{ padding: 0.3, maxZoom: 1 }}
            minZoom={0.1}
            nodes={nodes}
            edges={edges}
            nodeTypes={nodeTypes}
            edgeTypes={edgeTypes}
            connectionMode={ConnectionMode.Loose}
            connectionLineStyle={{ stroke: "var(--n-machine)", strokeWidth: 2 }}
            colorMode="dark"
            fitView
            onNodesChange={onNodesChange}
            onNodeDragStop={(_, node) => node.id !== ENTRY && apply([moveStateEdit(machine, node.id, node.position)])}
            onEdgeClick={(_, edge) =>
              edge.data !== undefined && edge.data.index >= 0 && onSelect({ transition: edge.data.index })
            }
            onConnect={onConnect}
            onEdgesDelete={(gone) =>
              apply(
                removeTransitionEdits(
                  machine,
                  gone.flatMap((e) => (e.data !== undefined && e.data.index >= 0 ? [e.data.index] : [])),
                ),
              )
            }
            onPaneClick={() => onSelect(undefined)}
            deleteKeyCode={["Backspace", "Delete"]}
            onNodesDelete={(ns) =>
              apply(ns.filter((n) => n.id !== ENTRY).flatMap((n) => removeStateEdits(graph, machine, n.id)))
            }
          >
            <Background gap={20} size={1.6} />
            <Controls showInteractive={false} />
          </ReactFlow>
        </MachineActions.Provider>
      </div>
    </div>
  );
}
