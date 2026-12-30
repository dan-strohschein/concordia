// A brain's tab (M23b 23b.1, ADR-0304): a Behavior `.graph.ron` or a `.bt.ron` as a left-to-right
// tree that arranges itself. A pure Engine API client: `ai.brain_read` gives the graph, the order
// and the problems, and is read again whenever a file changes, whoever changed it.
import { Background, Controls, type Edge, type Node, ReactFlow, type ReactFlowInstance } from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { Coalescer } from "../engine/coalesce";
import type { EditorSession } from "../engine/session";
import { Button } from "../ui/Button";
import "../ui/styles";
import { isAgentEdit } from "../workspace/presence";
import { above, below, type Brain, type BrainReading, cardsOf, matches } from "./brain";
import { BrainCard, type CardData, FoldContext } from "./BrainCard";
import { BrainDetails } from "./BrainDetails";
import { CARD_WIDTH, layout, LOOSE_GAP, type Place } from "./layout";

const TOPICS = new Set(["edit", "asset", "scene"]);
const LOOSE_HEADING = "loose-heading";

function LooseHeading() {
  return <div className="cn-brain-loose">Linked to nothing: these never run</div>;
}
const nodeTypes = { card: BrainCard, heading: LooseHeading };
const FIT = { padding: 0.12, maxZoom: 1 };
const noFolds: ReadonlySet<string> = new Set();

type FlowNode = Node<CardData> | Node<Record<string, never>>;

const box = (p: Place) => ({
  position: { x: p.x, y: p.y },
  width: CARD_WIDTH,
  height: p.height,
  draggable: false,
  connectable: false,
});

/** The cards and links to draw. */
function toFlow(brain: Brain, folded: ReadonlySet<string>, selected: string | undefined, find: string) {
  const at = layout(brain, folded);
  const loose = new Set(brain.loose.flatMap((id) => [id, ...below(brain.cards, id)]));
  const shown = Object.values(brain.cards).flatMap((card) => {
    const place = at[card.id];
    return place === undefined ? [] : [{ card, place }];
  });
  const nodes: FlowNode[] = shown.map(({ card, place }) => ({
    id: card.id,
    type: "card",
    selected: card.id === selected,
    data: {
      card,
      hidden: folded.has(card.id) ? below(brain.cards, card.id).length : 0,
      loose: loose.has(card.id),
      dim: find !== "" && !matches(card, find),
    },
    ...box(place),
  }));
  const first = at[brain.loose[0] ?? ""];
  if (first !== undefined)
    nodes.push({
      id: LOOSE_HEADING,
      type: "heading",
      data: {},
      selectable: false,
      ...box({ x: 0, y: first.y - LOOSE_GAP / 2, height: 24 }),
    });
  const edges: Edge[] = shown
    .filter(({ card }) => card.parent !== undefined)
    .map(({ card }) => ({
      id: `${card.parent}->${card.id}`,
      source: card.parent ?? "",
      target: card.id,
      selectable: false,
      className: "cn-brain-link",
    }));
  return { nodes, edges };
}

/** Reads the brain now and whenever a file changes. */
function useBrain(session: EditorSession, path: string, onAgentEdit?: () => void) {
  const [reading, setReading] = useState<BrainReading>();
  const [error, setError] = useState<string>();
  const agentEdit = useRef(onAgentEdit);
  useEffect(() => {
    agentEdit.current = onAgentEdit;
  });
  useEffect(() => {
    let stopped = false;
    let last: string | undefined;
    let byAgent = false;
    const reader = new Coalescer(async () => {
      const agent = byAgent;
      byAgent = false;
      try {
        const next = await session.call<BrainReading>("ai.brain_read", { path });
        if (stopped) return;
        setError(undefined);
        // Most edits are to other files: the same brain keeps its cards.
        const text = JSON.stringify(next);
        if (text === last) return;
        if (agent && last !== undefined) agentEdit.current?.();
        last = text;
        setReading(next);
      } catch (e) {
        if (!stopped) setError(e instanceof Error ? e.message : String(e));
      }
    });
    reader.request();
    const off = session.onEvent((e) => {
      if (isAgentEdit(e)) byAgent = true;
      if (TOPICS.has(e.topic)) reader.request();
    });
    return () => {
      stopped = true;
      off();
    };
  }, [session, path]);
  return { reading, error };
}

interface Props {
  session: EditorSession;
  /** The `.graph.ron` or `.bt.ron` file. */
  path: string;
  /** Opens the brain's nodes in the graph panel. */
  onOpenGraph: () => void;
  /** Called when an agent's edit changed this brain (its workspace tab shows presence). */
  onAgentEdit?: () => void;
}

export function BrainPanel({ session, path, onOpenGraph, onAgentEdit }: Props) {
  const { reading, error } = useBrain(session, path, onAgentEdit);
  const [flow, setFlow] = useState<ReactFlowInstance<FlowNode>>();
  const [folded, setFolded] = useState(noFolds);
  const [selected, setSelected] = useState<string>();
  const [query, setQuery] = useState("");
  const [last, setLast] = useState<string>();
  const find = query.trim().toLowerCase();

  const brain = useMemo(() => (reading === undefined ? undefined : cardsOf(reading)), [reading]);
  const drawn = useMemo(
    () => (brain === undefined ? undefined : toFlow(brain, folded, selected, find)),
    [brain, folded, selected, find],
  );
  const fold = useCallback(
    (id: string) =>
      setFolded((now) => {
        const next = new Set(now);
        if (!next.delete(id)) next.add(id);
        return next;
      }),
    [],
  );

  if (reading === undefined || brain === undefined || drawn === undefined)
    return (
      <p className={error === undefined ? "cn-mat-loading" : "cn-mat-loading cn-graph-error"}>{error ?? "Opening…"}</p>
    );

  const cards = Object.values(brain.cards);
  const hits = find === "" ? [] : cards.filter((c) => matches(c, find)).sort(byNumber);
  const wrong = reading.problems.length;
  /** Shows the next card that matches, opening any fold that hides it. */
  const findNext = () => {
    const next = hits[(hits.findIndex((c) => c.id === last) + 1) % hits.length];
    if (next === undefined) return;
    setLast(next.id);
    setSelected(next.id);
    const hiding = new Set(above(brain.cards, next.id));
    const open = new Set([...folded].filter((id) => !hiding.has(id)));
    setFolded(open);
    const at = layout(brain, open)[next.id];
    if (at !== undefined) void flow?.setCenter(at.x + CARD_WIDTH / 2, at.y + at.height / 2, { zoom: 1, duration: 200 });
  };
  const foldAll = () => {
    const top = brain.cards[brain.root ?? ""]?.children ?? [];
    setFolded(folded.size > 0 ? noFolds : new Set(top.filter((id) => brain.cards[id]?.children.length)));
  };

  return (
    <div className="cn-graph" aria-label={`Behavior: ${path}`} role="group">
      <div className="cn-graph-bar">
        <span className="cn-graph-path">{path}</span>
        <input
          className="cn-field"
          type="search"
          aria-label="Find a step"
          placeholder="Find a step"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setLast(undefined);
          }}
          onKeyDown={(e) => e.key === "Enter" && findNext()}
        />
        {find !== "" && <span role="status">{hits.length === 1 ? "1 match" : `${hits.length} matches`}</span>}
        <span style={{ flex: 1 }} />
        <Button onClick={foldAll}>{folded.size > 0 ? "Unfold all" : "Fold branches"}</Button>
        <Button onClick={() => void flow?.fitView({ ...FIT, duration: 200 })}>Fit</Button>
        {reading.editable && <Button onClick={onOpenGraph}>Edit as graph</Button>}
      </div>
      {!reading.editable && (
        <p className="cn-brain-banner">This text file opens to look at. A graph made from it can be edited.</p>
      )}
      {[...(error === undefined ? [] : [error]), ...brain.problems].map((p) => (
        <p key={p} className="cn-brain-banner cn-graph-error" role="alert">
          {p}
        </p>
      ))}
      <div className="cn-brain-body">
        <div className="cn-graph-canvas">
          <FoldContext.Provider value={fold}>
            <ReactFlow<FlowNode>
              onInit={setFlow}
              nodes={drawn.nodes}
              edges={drawn.edges}
              nodeTypes={nodeTypes}
              colorMode="dark"
              fitView
              fitViewOptions={FIT}
              minZoom={0.1}
              nodesConnectable={false}
              deleteKeyCode={null}
              onNodeClick={(_, node) => setSelected(node.type === "card" ? node.id : undefined)}
              onPaneClick={() => setSelected(undefined)}
            >
              <Background gap={20} size={1.6} />
              <Controls showInteractive={false} />
            </ReactFlow>
          </FoldContext.Provider>
          <div className="cn-graph-check" data-ok={wrong === 0} role="status">
            {wrong === 0
              ? `${reading.order.length} steps, no problems`
              : `${wrong} ${wrong === 1 ? "problem" : "problems"}`}
          </div>
        </div>
        <BrainDetails graph={reading.graph} card={brain.cards[selected ?? ""]} />
      </div>
    </div>
  );
}

const byNumber = (a: { step: { number?: number } }, b: { step: { number?: number } }) =>
  (a.step.number ?? Infinity) - (b.step.number ?? Infinity) || 0;
