// The Animation Blueprint editor (M20 20.12, ADR-0422), laid out like Unreal's: the toolbar
// (Compile as a live status, Find), the viewport over My Blueprint on the left, the AnimGraph with
// its breadcrumbs in the centre, Details | Preview Scene Settings on the right over the Asset
// Browser. Every gesture is one `animgraph.apply` (one undo step); the graph is written while it
// doesn't compile yet, and the tab re-reads on edit and asset events.
import {
  Background,
  Controls,
  ReactFlow,
  type Connection,
  type Edge,
  type Node,
  type NodeChange,
  type ReactFlowInstance,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { PaneTabs } from "../anim/AnimEditor";
import { AssetBrowser } from "../anim/AssetBrowser";
import { type AnimView, DEFAULT_SCENE, DEFAULT_VIEW, type SceneSettings } from "../anim/clip";
import { PreviewSettings } from "../anim/PreviewSettings";
import type { MethodAnimClipsResult } from "../api/generated/MethodAnimClipsResult";
import type { MethodAnimgraphApplyResult } from "../api/generated/MethodAnimgraphApplyResult";
import type { MethodAnimgraphReadResult } from "../api/generated/MethodAnimgraphReadResult";
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { GraphWire } from "../graph/GraphWire";
import { Icon } from "../icons/Icon";
import { widgetFor, type Widget } from "../inspector/widgets";
import { Button } from "../ui/Button";
import { Splitter, usePaneSize } from "../ui/Splitter";
import "../ui/styles";
import { AnimCard, AnimCardActions } from "./AnimCard";
import { AnimGraphViewport } from "./AnimGraphViewport";
import {
  type AnimGraph,
  type AnimGraphDiagnostic,
  type AnimGraphEdit,
  addEdits,
  type CardData,
  clipLabel,
  compile,
  connectEdits,
  freshName,
  freshNode,
  fromJson,
  LABELS,
  moveEdit,
  OUTPUT,
  PALETTE,
  tidyEdits,
  toGraph,
  unplugEdits,
  type Variant,
} from "./graphModel";
import { ANIM_GRAPH, MyBlueprint, VariableDetails } from "./MyBlueprint";
import { NodeDetails } from "./NodeDetails";

interface Props {
  session: EditorSession;
  /** The `.animgraph.ron` file. */
  path: string;
  shown: boolean;
}

const nodeTypes = { anim: AnimCard };
const edgeTypes = { wire: GraphWire };
const DRAG_TYPE = "application/x-concordia-anim-node";
const NO_MOVES: Record<string, { x: number; y: number }> = {};

interface Loaded {
  graph: AnimGraph;
  diagnostics: AnimGraphDiagnostic[];
  nodeWidget: Widget;
}

/** What Details shows: a node or a variable. */
type Selection = { node: string } | { variable: string } | undefined;

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

async function load(session: EditorSession, path: string): Promise<Loaded> {
  const [read, schema] = await Promise.all([
    session.call<MethodAnimgraphReadResult>("animgraph.read", { path }),
    session.schema("AnimGraph") as Promise<Record<string, unknown>>,
  ]);
  const defs = (schema["$defs"] as Record<string, unknown> | undefined) ?? {};
  return {
    graph: fromJson(read.graph),
    diagnostics: read.diagnostics,
    nodeWidget: widgetFor(defs["AnimNode"], defs),
  };
}

export function AnimGraphEditor({ session, path, shown }: Props) {
  const [loaded, setLoaded] = useState<Loaded>();
  const [error, setError] = useState<string>();
  const [revision, setRevision] = useState(0);
  const [selection, setSelection] = useState<Selection>();
  const [open, setOpen] = useState(ANIM_GRAPH);
  const [view, setView] = useState<AnimView>(DEFAULT_VIEW);
  const [scene, setScene] = useState<SceneSettings>(DEFAULT_SCENE);
  const [clips, setClips] = useState<string[]>([]);
  const [find, setFind] = useState("");
  const [problemsShown, setProblemsShown] = useState(false);
  // Cards being dragged, until the engine's layout has them (the revision they were dragged in).
  const [dragging, setDragging] = useState<{ revision: number; at: Record<string, { x: number; y: number }> }>({
    revision: 0,
    at: {},
  });
  const [flowApi, setFlowApi] = useState<ReactFlowInstance<Node<CardData>>>();
  // Tidy fits the view once the engine's new layout is read back.
  const refit = useRef(false);
  const [left, setLeft] = usePaneSize("animgraph.left", 300, 200, 560);
  const [right, setRight] = usePaneSize("animgraph.right", 300, 200, 560);
  const [viewportHeight, setViewportHeight] = useState(260);
  const [browserHeight, setBrowserHeight] = usePaneSize("animgraph.browser", 240, 120, 600);

  const refresh = useCallback(() => {
    load(session, path).then(
      (next) => {
        setLoaded(next);
        setRevision((r) => r + 1);
      },
      (e: unknown) => setError(message(e)),
    );
  }, [session, path]);
  useEffect(refresh, [refresh]);
  useEffect(
    () =>
      session.onEvent((event) => {
        if (event.topic === "edit" || event.topic === "asset") refresh();
      }),
    [session, refresh],
  );
  useEffect(() => {
    session.call<MethodAnimClipsResult>("anim.clips", {}).then(
      (r) => setClips(r.clips.map((c) => c.clip)),
      () => setClips([]),
    );
  }, [session, revision]);

  /** Applies a gesture's edits as one undo step; the edit event re-reads the graph. */
  const apply = useCallback(
    (edits: AnimGraphEdit[]) => {
      if (edits.length === 0) return;
      session.call<MethodAnimgraphApplyResult>("animgraph.apply", { path, edits, actor: EDITOR_ACTOR }).then(
        (r) => {
          setError(undefined);
          setLoaded((l) => (l === undefined ? l : { ...l, diagnostics: r.diagnostics }));
        },
        (e: unknown) => setError(message(e)),
      );
    },
    [session, path],
  );

  const graph = loaded?.graph;
  const diagnostics = useMemo(() => loaded?.diagnostics ?? [], [loaded]);
  const compiled = useMemo(() => (graph === undefined ? undefined : compile(graph, diagnostics)), [graph, diagnostics]);
  useEffect(() => {
    if (!refit.current || flowApi === undefined) return;
    refit.current = false;
    requestAnimationFrame(() => void flowApi.fitView({ padding: 0.2, duration: 200 }));
  }, [graph, flowApi]);
  const moved = dragging.revision === revision ? dragging.at : NO_MOVES;
  const cards = useMemo(
    () => (graph === undefined ? { nodes: [], edges: [] } : toGraph(graph, diagnostics, moved)),
    [graph, diagnostics, moved],
  );
  const selectedNode = selection !== undefined && "node" in selection ? selection.node : undefined;
  const found = find.trim().toLowerCase();
  const nodes = useMemo(
    () =>
      cards.nodes.map((n) => ({
        ...n,
        selected: n.id === selectedNode,
        className: found !== "" && !n.data.name.toLowerCase().includes(found) ? "cn-anim-dim" : "",
      })),
    [cards, selectedNode, found],
  );

  if (loaded === undefined || graph === undefined || compiled === undefined)
    return <p className="cn-anim-loading">{error ?? "Opening…"}</p>;

  const add = (variant: Variant, where?: { x: number; y: number }, clip?: string) => {
    const node = freshNode(variant, clip ?? clips[0]);
    if (node === undefined) {
      setError("A Sequence Player needs an animation: import one first.");
      return;
    }
    const name = freshName(graph, variant === "Clip" ? clipLabel(clip ?? clips[0] ?? "clip") : LABELS[variant]);
    const at = where ?? { x: -300, y: Object.keys(graph.nodes).length * 40 };
    apply(addEdits(graph, node, name, at));
    setSelection({ node: name });
  };
  const remove = (name: string) => {
    if (selectedNode === name) setSelection(undefined);
    apply([{ RemoveNode: { name } }]);
  };
  const onConnect = (c: Connection) => {
    // A wire drawn from an input pin to an output arrives reversed: the pose flows source → target.
    const plan = connectEdits(graph, c.source, c.target, c.targetHandle ?? "");
    if ("refused" in plan) setError(plan.refused);
    else apply(plan.edits);
  };
  const onEdgesDelete = (edges: Edge[]) =>
    apply(edges.flatMap((e) => unplugEdits(graph, e.target, e.targetHandle ?? "")));
  const onNodesChange = (changes: NodeChange<Node<CardData>>[]) => {
    for (const c of changes) {
      if (c.type === "position" && c.position !== undefined) {
        const to = c.position;
        setDragging((d) => ({ revision, at: { ...(d.revision === revision ? d.at : {}), [c.id]: to } }));
      }
      if (c.type === "select" && c.selected) setSelection(c.id === OUTPUT ? undefined : { node: c.id });
    }
  };
  // Let go: the position is saved (cosmetic, one undo step); the Output Pose isn't a node.
  const onNodeDragStop = (_: unknown, node: Node<CardData>) => {
    if (node.id !== OUTPUT) apply([moveEdit(node.id, node.position)]);
  };
  const drop = (e: React.DragEvent) => {
    const at = flowApi?.screenToFlowPosition({ x: e.clientX, y: e.clientY });
    const clip = e.dataTransfer.getData("application/x-concordia-clip");
    if (clip !== "") {
      e.preventDefault();
      add("Clip", at, clip);
      return;
    }
    const variant = e.dataTransfer.getData(DRAG_TYPE) as Variant;
    if (!PALETTE.some((p) => p.variant === variant)) return;
    e.preventDefault();
    add(variant, at);
  };
  const findNext = () => {
    const hit = cards.nodes.find((n) => n.id !== OUTPUT && n.data.name.toLowerCase().includes(found));
    if (hit === undefined) return;
    setSelection({ node: hit.id });
    void flowApi?.fitView({ nodes: [{ id: hit.id }], padding: 0.6, duration: 200 });
  };

  const status = compiled.status;
  const statusLabel = status === "ok" ? "Compiled" : status === "warn" ? "Compiled with warnings" : "Compile errors";
  return (
    <div className="cn-anim cn-animgraph" aria-label={`Animation Blueprint: ${path}`}>
      <div role="toolbar" aria-label="Animation Blueprint toolbar" className="cn-anim-toolbar">
        <div style={{ position: "relative" }}>
          <Button
            className="cn-animgraph-compile"
            data-status={status}
            aria-expanded={problemsShown}
            title="The graph compiles as you edit: click for its problems"
            onClick={() => setProblemsShown(!problemsShown)}
          >
            <Icon name={status === "error" ? "compileError" : status === "warn" ? "warning" : "compiled"} size={14} />
            Compile
          </Button>
          {problemsShown && (
            <div role="dialog" aria-label="Compiler Results" className="cn-animgraph-problems">
              <div className="cn-anim-section">{statusLabel}</div>
              {compiled.problems.length === 0 ? (
                <p className="cn-anim-hint">No problems.</p>
              ) : (
                <ul>
                  {compiled.problems.map((p, i) => (
                    <li key={i}>{p}</li>
                  ))}
                </ul>
              )}
            </div>
          )}
        </div>
        <span className="cn-animgraph-status" data-status={status} role="status" aria-label="Compile status">
          {statusLabel}
        </span>
        <label className="cn-animgraph-find">
          <Icon name="inspect" size={12} />
          <input
            aria-label="Find"
            placeholder="Find"
            value={find}
            onChange={(e) => setFind(e.target.value)}
            onKeyDown={(e) => (e.key === "Enter" ? findNext() : undefined)}
          />
        </label>
        <span className="cn-anim-spacer" />
        <Button
          title="Lays the nodes out again"
          onClick={() => {
            refit.current = true;
            apply(tidyEdits(graph));
          }}
        >
          Tidy
        </Button>
      </div>
      {error !== undefined && (
        <p role="alert" className="cn-anim-error-bar">
          {error}
          <Button onClick={() => setError(undefined)}>Dismiss</Button>
        </p>
      )}
      <div className="cn-anim-top">
        <aside
          className="cn-anim-pane cn-animgraph-left"
          style={{ width: left }}
          aria-label="Viewport and My Blueprint"
        >
          <section className="cn-animgraph-viewport" style={{ height: viewportHeight }} aria-label="Viewport">
            <AnimGraphViewport
              session={session}
              path={path}
              playable={status !== "error"}
              reason={status === "error" ? (compiled.problems[0] ?? undefined) : undefined}
              view={view}
              onView={setView}
              scene={scene}
              shown={shown}
              revision={revision}
            />
          </section>
          <Splitter
            orientation="horizontal"
            label="Resize the viewport"
            size={viewportHeight}
            min={120}
            max={600}
            onSize={setViewportHeight}
          />
          <MyBlueprint
            graph={graph}
            open={open}
            onOpen={setOpen}
            selected={selection !== undefined && "variable" in selection ? selection.variable : undefined}
            onSelect={(variable) => setSelection({ variable })}
            apply={apply}
          />
        </aside>
        <Splitter
          orientation="vertical"
          label="Resize the left panel"
          size={left}
          min={200}
          max={560}
          onSize={setLeft}
        />
        <section className="cn-anim-centre cn-animgraph-centre" aria-label="Graph">
          <nav aria-label="Breadcrumbs" className="cn-animgraph-crumbs">
            <button onClick={() => setOpen(ANIM_GRAPH)}>{path.slice(path.lastIndexOf("/") + 1)}</button>
            <span>›</span>
            <button aria-current={open === ANIM_GRAPH ? "page" : undefined} onClick={() => setOpen(ANIM_GRAPH)}>
              {ANIM_GRAPH}
            </button>
            {open !== ANIM_GRAPH && (
              <>
                <span>›</span>
                <span aria-current="page">{open}</span>
              </>
            )}
          </nav>
          <div className="cn-graph-body">
            <div className="cn-graph-palette">
              <div className="cn-graph-palette-hint">Drag a node onto the graph</div>
              <ul role="listbox" aria-label="Anim nodes" className="cn-graph-options">
                {PALETTE.map(({ variant, doc }) => (
                  <li
                    key={variant}
                    role="option"
                    aria-selected={false}
                    title={doc}
                    className="cn-graph-option"
                    data-effect="edge"
                    draggable
                    onDragStart={(e) => {
                      e.dataTransfer.setData(DRAG_TYPE, variant);
                      e.dataTransfer.effectAllowed = "copy";
                    }}
                    onClick={() => add(variant)}
                  >
                    <Icon name="grip" size={14} />
                    <span>{LABELS[variant]}</span>
                  </li>
                ))}
              </ul>
            </div>
            <div
              className="cn-graph-canvas"
              aria-label="AnimGraph"
              onDragOver={(e) => {
                const types = e.dataTransfer.types;
                if (types.includes(DRAG_TYPE) || types.includes("application/x-concordia-clip")) {
                  e.preventDefault();
                  e.dataTransfer.dropEffect = "copy";
                }
              }}
              onDrop={drop}
            >
              <AnimCardActions.Provider value={{ remove }}>
                <ReactFlow
                  onInit={setFlowApi}
                  fitViewOptions={{ padding: 0.2 }}
                  minZoom={0.1}
                  nodes={nodes}
                  edges={cards.edges}
                  nodeTypes={nodeTypes}
                  edgeTypes={edgeTypes}
                  connectionLineStyle={{ stroke: "var(--t-pose)", strokeWidth: 2 }}
                  colorMode="dark"
                  fitView
                  onNodesChange={onNodesChange}
                  onNodeDragStop={onNodeDragStop}
                  onConnect={onConnect}
                  onEdgesDelete={onEdgesDelete}
                  onPaneClick={() => setSelection(undefined)}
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
        </section>
        <Splitter
          orientation="vertical"
          label="Resize the right panel"
          size={right}
          min={200}
          max={560}
          onSize={setRight}
          grows={-1}
        />
        <aside className="cn-anim-pane cn-animgraph-right" style={{ width: right }} aria-label="Details">
          <div className="cn-animgraph-details">
            <PaneTabs tabs={["Details", "Preview Scene Settings"]}>
              {(tab) =>
                tab === "Details" ? (
                  selection !== undefined && "node" in selection ? (
                    <NodeDetails
                      graph={graph}
                      name={selection.node}
                      nodeWidget={loaded.nodeWidget}
                      clips={clips}
                      apply={apply}
                      onRenamed={(to) => setSelection({ node: to })}
                    />
                  ) : selection !== undefined ? (
                    <VariableDetails
                      graph={graph}
                      name={selection.variable}
                      apply={apply}
                      onRenamed={(to) => setSelection({ variable: to })}
                    />
                  ) : (
                    <p className="cn-anim-hint">Select a node or a variable.</p>
                  )
                ) : (
                  <PreviewSettings
                    scene={scene}
                    onScene={(change) => setScene((s) => ({ ...s, ...change }))}
                    speed={1}
                    onSpeed={() => undefined}
                  />
                )
              }
            </PaneTabs>
          </div>
          <Splitter
            orientation="horizontal"
            label="Resize the Asset Browser"
            size={browserHeight}
            min={120}
            max={600}
            onSize={setBrowserHeight}
            grows={-1}
          />
          <section className="cn-animgraph-browser" style={{ height: browserHeight }} aria-label="Asset Browser">
            <div className="cn-anim-pane-title">Asset Browser</div>
            <AssetBrowser
              session={session}
              current=""
              onPreview={() => undefined}
              onOpen={(clip) => add("Clip", undefined, clip)}
              revision={revision}
            />
          </section>
        </aside>
      </div>
    </div>
  );
}
