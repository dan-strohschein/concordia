// The material's layer graph tab (M18 18.25, ADR-0385): layers and the stacks, blends and
// coverage that combine them, wired into the output. A finished change saves with one
// `material.edit`; an unfinished one (a card not wired in) stays a draft with the reason shown.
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
import { useCallback, useEffect, useMemo, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { GraphWire } from "../graph/GraphWire";
import { Icon } from "../icons/Icon";
import { Button } from "../ui/Button";
import { DraftField } from "../ui/Field";
import "../ui/styles";
import {
  addNode,
  connect,
  disconnect,
  freeSpot,
  OUTPUT,
  PALETTE,
  problem,
  removeNode,
  renameNode,
  titleOf,
  toGraph,
  type CardData,
  type Variant,
} from "./graphModel";
import { LiveRow } from "./LiveField";
import { ImageChooserProvider } from "./ImageChooser";
import { loadMaterial, reason, type Loaded } from "./load";
import { CardActions, MaterialCard } from "./MaterialCard";
import { MaterialPreview } from "./MaterialPreview";
import { fieldsOf, LayerGroups, SurfaceRows } from "./MaterialSettings";
import { DEFAULT_VIEW, nodeVariant, type MaterialJson, type PreviewView } from "./model";

interface Props {
  session: EditorSession;
  path: string;
  shown: boolean;
}

const nodeTypes = { card: MaterialCard };
const edgeTypes = { wire: GraphWire };
const DRAG_TYPE = "application/x-concordia-material-node";
type At = Record<string, { x: number; y: number }>;

/** The engine names the node it refused in `data.pointer` (`/nodes/<name>/...`). */
function refusedNode(e: unknown): string | undefined {
  const data = (e as { data?: { pointer?: unknown } }).data;
  const match = typeof data?.pointer === "string" ? /^\/nodes\/([^/]+)/.exec(data.pointer) : null;
  return match?.[1];
}

export function MaterialGraph({ session, path, shown }: Props) {
  const [loaded, setLoaded] = useState<Loaded>();
  const [draft, setDraft] = useState<MaterialJson>();
  const [error, setError] = useState<{ text: string; node?: string | undefined }>();
  const [selected, setSelected] = useState<string>();
  const [at, setAt] = useState<At>({});
  const [view, setView] = useState<PreviewView>(DEFAULT_VIEW);
  const [flowApi, setFlowApi] = useState<ReactFlowInstance<Node<CardData>>>();

  // A re-read updates what is saved and keeps an unfinished or refused draft.
  const refresh = useCallback(() => {
    loadMaterial(session, path).then(setLoaded, (e: unknown) => setError({ text: reason(e) }));
  }, [session, path]);
  useEffect(refresh, [refresh]);
  // Edit events don't name files (an unimported file has no asset event): any edit re-reads.
  useEffect(
    () =>
      session.onEvent((event) => {
        if (event.topic === "edit" || (event.topic === "asset" && event["path"] === path)) refresh();
      }),
    [session, path, refresh],
  );

  const material = draft ?? loaded?.material;
  const unfinished = material === undefined ? undefined : problem(material);
  const graph = useMemo(
    () => (material === undefined ? { nodes: [], edges: [] } : toGraph(material, at, error?.node)),
    [material, at, error?.node],
  );
  const nodes = useMemo(() => graph.nodes.map((n) => ({ ...n, selected: n.id === selected })), [graph, selected]);

  /** Shows `next`; saves it when the engine would take it, else keeps it as a draft. */
  const save = (next: MaterialJson) => {
    // Cards stay where they show: a new wire never reshuffles the layout (Tidy does).
    setAt((a) => ({ ...Object.fromEntries(graph.nodes.map((n) => [n.id, n.position])), ...a }));
    if (JSON.stringify(next) === JSON.stringify(loaded?.material)) {
      setDraft(undefined);
      setError(undefined);
      return;
    }
    setDraft(next);
    const why = problem(next);
    if (why !== undefined) {
      setError(undefined);
      return;
    }
    session.call("material.edit", { path, material: next, actor: EDITOR_ACTOR }).then(
      () => {
        setLoaded((l) => (l === undefined ? l : { ...l, material: next, migrated: false }));
        setDraft(undefined);
        setError(undefined);
      },
      (e: unknown) => setError({ text: reason(e), node: refusedNode(e) }),
    );
  };

  if (loaded === undefined || material === undefined)
    return <p className="cn-mat-loading">{error?.text ?? "Opening…"}</p>;

  const add = (variant: Variant, where?: { x: number; y: number }) => {
    const [next, name] = addNode(material, variant);
    // A dropped card stays where it fell; a clicked one joins the free column left of the graph.
    setAt((a) => ({ ...a, [name]: where ?? freeSpot(graph.nodes) }));
    if (where === undefined) requestAnimationFrame(() => void flowApi?.fitView({ padding: 0.2 }));
    setSelected(name);
    save(next);
  };
  const remove = (name: string) => {
    if (selected === name) setSelected(undefined);
    save(removeNode(material, name));
  };
  const onConnect = (c: Connection) => {
    const next = connect(material, c.source, c.target, c.targetHandle ?? "");
    if (next === undefined) setError({ text: "That wire would make a loop: a layer can't contain itself." });
    else save(next);
  };
  const onEdgesDelete = (edges: Edge[]) =>
    save(edges.reduce((m, e) => disconnect(m, e.target, e.targetHandle ?? ""), material));
  // Cards move as they are dragged; the rest of React Flow's changes it keeps itself.
  const onNodesChange = (changes: NodeChange<Node<CardData>>[]) => {
    for (const c of changes) {
      if (c.type === "position" && c.position !== undefined) {
        const to = c.position;
        setAt((a) => ({ ...a, [c.id]: to }));
      }
      if (c.type === "select" && c.selected) setSelected(c.id);
    }
  };
  const drop = (e: React.DragEvent) => {
    const variant = e.dataTransfer.getData(DRAG_TYPE) as Variant;
    if (!PALETTE.some((p) => p.variant === variant)) return;
    e.preventDefault();
    add(variant, flowApi?.screenToFlowPosition({ x: e.clientX, y: e.clientY }));
  };

  const status = error?.text ?? unfinished;
  return (
    <ImageChooserProvider session={session}>
      <CardActions.Provider value={{ remove }}>
        <div className="cn-graph cn-mat-graph" aria-label={`Material graph: ${path}`}>
          <div className="cn-graph-bar">
            <span className="cn-graph-path">{path}</span>
            <span style={{ flex: 1 }} />
            <Button
              title="Lays the cards out again from the output"
              onClick={() => {
                setAt({});
                requestAnimationFrame(() => void flowApi?.fitView({ padding: 0.2 }));
              }}
            >
              Tidy
            </Button>
            {draft !== undefined && (
              <Button
                onClick={() => {
                  setDraft(undefined);
                  setError(undefined);
                }}
              >
                Revert
              </Button>
            )}
          </div>
          {status !== undefined && (
            <div role="alert" className="cn-mat-error">
              {status}
            </div>
          )}
          <div className="cn-graph-body">
            <div className="cn-graph-palette">
              <div className="cn-graph-palette-hint">Drag a node onto the graph</div>
              <ul role="listbox" aria-label="nodes" className="cn-graph-options">
                {PALETTE.map(({ variant, title, doc }) => {
                  const family = variant === "Slab" ? "layer" : "operator";
                  return (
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
                      style={{ "--node": `var(--n-${family})` } as React.CSSProperties}
                    >
                      <Icon name="grip" size={14} />
                      <span>{title}</span>
                    </li>
                  );
                })}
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
                fitViewOptions={{ padding: 0.2 }}
                minZoom={0.1}
                nodes={nodes}
                edges={graph.edges}
                nodeTypes={nodeTypes}
                edgeTypes={edgeTypes}
                connectionLineStyle={{ stroke: "var(--t-layer)", strokeWidth: 2 }}
                colorMode="dark"
                fitView
                onNodesChange={onNodesChange}
                onConnect={onConnect}
                onEdgesDelete={onEdgesDelete}
                onPaneClick={() => setSelected(undefined)}
                deleteKeyCode={["Backspace", "Delete"]}
                onNodesDelete={(ns) => save(ns.reduce((m, n) => removeNode(m, n.id), material))}
              >
                <Background gap={20} size={1.6} />
                <Controls showInteractive={false} />
              </ReactFlow>
              <div className="cn-graph-check" data-ok={status === undefined} aria-live="polite">
                {status === undefined ? "saved" : draft !== undefined ? "not saved" : "refused"}
              </div>
            </div>
            <aside className="cn-mat-graph-side" aria-label="Node settings">
              <div className="cn-mat-graph-preview">
                <MaterialPreview
                  session={session}
                  // An unfinished draft can't render: the preview keeps the saved material.
                  material={unfinished === undefined ? material : loaded.material}
                  view={view}
                  onView={setView}
                  shown={shown}
                  compact
                />
              </div>
              <NodeSettings
                loaded={loaded}
                material={material}
                selected={selected}
                onSelect={setSelected}
                onLive={setDraft}
                onCommit={save}
              />
            </aside>
          </div>
        </div>
      </CardActions.Provider>
    </ImageChooserProvider>
  );
}

/** The selected card's settings: the surface for the output, a layer's sections, an operator's fields. */
function NodeSettings(props: {
  loaded: Loaded;
  material: MaterialJson;
  selected: string | undefined;
  onSelect: (name: string) => void;
  onLive: (material: MaterialJson) => void;
  onCommit: (material: MaterialJson) => void;
}) {
  const { loaded, material, selected, onSelect, onLive, onCommit } = props;
  if (selected === undefined || (selected !== OUTPUT && !(selected in material.nodes)))
    return <p className="cn-mat-note">Select a card to change its settings.</p>;
  if (selected === OUTPUT)
    return (
      <details className="cn-mat-group" open>
        <summary>Surface</summary>
        <SurfaceRows material={material} materialWidget={loaded.materialWidget} onLive={onLive} onCommit={onCommit} />
      </details>
    );
  const [variant, value] = nodeVariant(material.nodes[selected]) ?? [];
  const rename = (
    <DraftField
      label={`Rename ${selected}`}
      shown={selected}
      parse={(t) => (renameNode(material, selected, t) === undefined ? undefined : t.trim())}
      onCommit={(value) => {
        const name = String(value);
        const next = renameNode(material, selected, name);
        if (next === undefined) return;
        onSelect(name);
        onCommit(next);
      }}
    />
  );
  if (variant === "Slab")
    return (
      <>
        <div className="cn-mat-rename">{rename}</div>
        <LayerGroups
          material={material}
          layerWidget={loaded.layerWidget}
          layer={selected}
          onLive={onLive}
          onCommit={onCommit}
        />
      </>
    );
  // An operator: its own fields, less the inputs the wires set.
  const widget = loaded.nodeWidget;
  const inner = widget.kind === "variant" ? widget.variants.find((v) => v.name === variant)?.inner : undefined;
  const fields =
    inner === undefined ? [] : fieldsOf(inner).filter((f) => !["top", "bottom", "a", "b", "node"].includes(f.name));
  const fieldsValue = (value ?? {}) as Record<string, unknown>;
  const set = (name: string, v: unknown): MaterialJson => ({
    ...material,
    nodes: { ...material.nodes, [selected]: { [variant ?? ""]: { ...fieldsValue, [name]: v } } },
  });
  return (
    <>
      <div className="cn-mat-rename">{rename}</div>
      <details className="cn-mat-group" open>
        <summary>{titleOf(variant ?? "")}</summary>
        {fields.map((f) => (
          <LiveRow
            key={f.name}
            field={f}
            value={fieldsValue[f.name]}
            onLive={(v) => onLive(set(f.name, v))}
            onCommit={(v) => onCommit(set(f.name, v))}
          />
        ))}
      </details>
    </>
  );
}
