// The graph panel (M4 4.11a, K1–K9): a visual editor over a `.graph.ron` file, and a pure Engine
// API client. It reads with `graph.read` and `graph.list_nodes`, re-reads on `edit` events (so an
// agent's edits show as they land), and every gesture is one `graph.apply` as `human:local`.
import { ReactFlow, Background, Controls, type Edge, type Node, type ReactFlowInstance } from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { Coalescer } from "../engine/coalesce";
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { Icon } from "../icons/Icon";
import type { PinKind } from "../theme/tokens";
import { Button } from "../ui/Button";
import "../ui/styles";
import { isAgentEdit } from "../workspace/presence";
import { GraphActionsContext, GraphNode } from "./GraphNode";
import { GraphWire } from "./GraphWire";
import {
  connectEdit,
  disconnectEdit,
  familyOf,
  toFlow,
  type Diagnostic,
  type GraphEdit,
  type GraphJson,
  type Library,
} from "./model";

interface Reading {
  text: string;
  graph: GraphJson;
  diagnostics: Diagnostic[];
  authors: Record<string, string>;
}

const nodeTypes = { graph: GraphNode };
const edgeTypes = { wire: GraphWire };
/** A wire being drawn leaves an output, so it starts ember. */
const drawing = { stroke: "var(--c-haze)", strokeWidth: 2 };
/** The colour key: what each pin and wire colour means. */
const TYPE_KEY: [PinKind, string][] = [
  ["exec", "exec"],
  ["bool", "bool"],
  ["int", "int"],
  ["float", "float"],
  ["string", "string"],
  ["vector", "vector"],
  ["rotation", "rotation"],
  ["entity", "entity"],
  ["asset", "asset"],
  ["struct", "struct"],
  ["generic", "any number"],
];

/** A palette drag carries the op under this type. */
const DRAG_TYPE = "application/x-concordia-node";
const FAMILY_ORDER = ["event", "flow", "math", "vector", "component", "variable", "signal", "behavior", "other"];

/** The palette: ops matching `query`, grouped by family, then by name. */
function paletteOf(library: Library, query: string): { op: string; family: string }[] {
  const q = query.trim().toLowerCase();
  return Object.keys(library)
    .filter((op) => q === "" || op.toLowerCase().includes(q))
    .map((op) => ({ op, family: familyOf(op, library[op]) }))
    .sort((a, b) => FAMILY_ORDER.indexOf(a.family) - FAMILY_ORDER.indexOf(b.family) || a.op.localeCompare(b.op));
}

/** `graphs/enemy.graph.ron` → `enemy` (the module name). */
function moduleOf(path: string): string {
  return (path.split("/").at(-1) ?? path).replace(/\.graph\.ron$/, "");
}

export function GraphPanel({
  session,
  path,
  roleColor = () => undefined,
  onAgentEdit,
}: {
  session: EditorSession;
  path: string;
  roleColor?: (actor: string) => string | undefined;
  /** Called when an agent's edit changed this graph (its workspace tab shows presence). */
  onAgentEdit?: () => void;
}) {
  const agentEdit = useRef(onAgentEdit);
  useEffect(() => {
    agentEdit.current = onAgentEdit;
  });
  const [reading, setReading] = useState<Reading>();
  const [library, setLibrary] = useState<Library>({});
  const [error, setError] = useState<string>();
  const [showText, setShowText] = useState(false);
  const [query, setQuery] = useState("");
  const [traceEntity, setTraceEntity] = useState("");
  const [executed, setExecuted] = useState<ReadonlySet<string>>(new Set());

  useEffect(() => {
    let stopped = false;
    session
      .call<{ nodes: Library }>("graph.list_nodes", {})
      .then((r) => (stopped ? undefined : setLibrary(r.nodes)))
      .catch((e: unknown) => setError(String(e)));
    // Read now, then again whenever an edit lands (anyone's): no polling. An agent edit that
    // changed what this graph reads lights its workspace tab (the event doesn't name the file).
    let last: string | undefined;
    let agentSince = false;
    const reader = new Coalescer(async () => {
      try {
        const byAgent = agentSince;
        agentSince = false;
        const r = await session.call<Reading>("graph.read", { path });
        const now = JSON.stringify(r.graph);
        if (byAgent && last !== undefined && now !== last) agentEdit.current?.();
        last = now;
        if (!stopped) {
          setReading(r);
          setError(undefined);
        }
      } catch (e) {
        if (!stopped) setError(String(e));
      }
    });
    reader.request();
    const unsubscribe = session.onEvent((e) => {
      if (isAgentEdit(e)) agentSince = true;
      if (e.topic === "edit" || e.topic === "scene") reader.request();
    });
    return () => {
      stopped = true;
      unsubscribe();
    };
  }, [session, path]);

  const apply = useCallback(
    (edits: GraphEdit[]) => {
      if (edits.length === 0) return;
      session.call("graph.apply", { path, edits, actor: EDITOR_ACTOR }).catch((e: unknown) => setError(String(e)));
    },
    [session, path],
  );

  const flow = useMemo(
    () =>
      reading
        ? toFlow(reading.graph, library, reading.diagnostics, reading.authors, executed)
        : { nodes: [], edges: [] },
    [reading, library, executed],
  );
  const overall = reading?.diagnostics.filter((d) => d.node_id == null) ?? [];
  const problems = reading?.diagnostics.length ?? 0;
  const palette = useMemo(() => paletteOf(library, query), [library, query]);
  const [flowApi, setFlowApi] = useState<ReactFlowInstance>();
  const add = (op: string, at: [number, number] | null) => {
    apply([{ AddNode: { id: null, op, at } }]);
    setQuery("");
  };
  const drop = (e: React.DragEvent) => {
    const op = e.dataTransfer.getData(DRAG_TYPE);
    if (op === "" || library[op] === undefined) return;
    e.preventDefault();
    const at = flowApi?.screenToFlowPosition({ x: e.clientX, y: e.clientY });
    add(op, at ? [Math.round(at.x), Math.round(at.y)] : null);
  };

  const trace = async () => {
    try {
      const r = await session.call<{ runs: { jobs: { executed: string[] }[] }[] }>("graph.trace", {
        module: moduleOf(path),
        entity: traceEntity,
        ticks: 1,
      });
      setExecuted(new Set(r.runs.flatMap((run) => run.jobs.flatMap((j) => j.executed))));
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <GraphActionsContext.Provider value={{ apply, roleColor }}>
      <div className="cn-graph" aria-label="Graph">
        <div className="cn-graph-bar">
          <span className="cn-graph-path">{path}</span>
          <span style={{ flex: 1 }} />
          <input
            aria-label="trace entity"
            className="cn-field"
            placeholder="entity id to trace"
            value={traceEntity}
            onChange={(e) => setTraceEntity(e.target.value)}
          />
          <Button
            onClick={() => void trace()}
            disabled={traceEntity.trim() === ""}
            title="Steps play one tick and shows what ran"
          >
            trace
          </Button>
          <Button aria-pressed={showText} onClick={() => setShowText((s) => !s)}>
            view as text
          </Button>
        </div>
        {(overall.length > 0 || error !== undefined) && (
          <div role="alert" style={{ color: "var(--c-plasma)", padding: "0 4px", fontSize: 12 }}>
            {error ?? overall.map((d) => d.message).join("; ")}
          </div>
        )}
        <div className="cn-graph-body">
          <div className="cn-graph-palette">
            <div className="cn-graph-palette-hint">Drag a node onto the graph</div>
            <input
              role="searchbox"
              aria-label="add node"
              className="cn-field"
              placeholder="Search nodes…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <ul role="listbox" aria-label="nodes" className="cn-graph-options">
              {palette.map(({ op, family }) => (
                <li
                  key={op}
                  role="option"
                  aria-selected={false}
                  title={library[op]?.docs}
                  className="cn-graph-option"
                  data-effect="edge"
                  draggable
                  onDragStart={(e) => {
                    e.dataTransfer.setData(DRAG_TYPE, op);
                    e.dataTransfer.effectAllowed = "copy";
                  }}
                  onClick={() => add(op, null)}
                  style={{ "--node": `var(--n-${family})` } as React.CSSProperties}
                >
                  <Icon name="grip" size={14} />
                  <span>{op}</span>
                </li>
              ))}
            </ul>
          </div>
          <div
            className="cn-graph-canvas"
            onDragOver={(e) => {
              if (e.dataTransfer.types.includes(DRAG_TYPE)) {
                e.preventDefault();
                e.dataTransfer.dropEffect = "copy";
              }
            }}
            onDrop={drop}
          >
            <ReactFlow
              onInit={setFlowApi}
              // Mounted once the graph has loaded, so the first fit sees every node.
              key={reading === undefined ? "loading" : "ready"}
              fitViewOptions={{ padding: 0.12 }}
              // React Flow stops at 0.5 by default: too close for a wide graph to fit.
              minZoom={0.1}
              nodes={flow.nodes}
              edges={flow.edges}
              nodeTypes={nodeTypes}
              edgeTypes={edgeTypes}
              connectionLineStyle={drawing}
              colorMode="dark"
              fitView
              onConnect={(c) => {
                const edit = connectEdit(c);
                if (edit) apply([edit]);
              }}
              onEdgesDelete={(edges: Edge[]) => apply(edges.flatMap((e) => disconnectEdit(e) ?? []))}
              onNodeDragStop={(_, node: Node) =>
                apply([{ SetPosition: { node: node.id, at: [node.position.x, node.position.y] } }])
              }
              deleteKeyCode={["Backspace", "Delete"]}
              onNodesDelete={(nodes: Node[]) => apply(nodes.map((n) => ({ RemoveNode: { id: n.id } })))}
            >
              <Background gap={20} size={1.6} />
              <Controls showInteractive={false} />
            </ReactFlow>
            <ul className="cn-graph-key" aria-label="Pin colours">
              {TYPE_KEY.map(([kind, label]) => (
                <li key={kind} style={{ "--pin": `var(--t-${kind})` } as React.CSSProperties}>
                  {label}
                </li>
              ))}
            </ul>
            <div className="cn-graph-check" data-ok={problems === 0} aria-live="polite">
              graph.check · {problems} {problems === 1 ? "error" : "errors"}
            </div>
          </div>
          {showText && (
            <pre aria-label="graph text" style={{ flex: 1, overflow: "auto", margin: 0, padding: 6, fontSize: 11 }}>
              {reading?.text ?? ""}
            </pre>
          )}
        </div>
      </div>
    </GraphActionsContext.Provider>
  );
}
