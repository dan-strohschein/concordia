// A brain's tab (M23b 23b.1, ADR-0304): a Behavior `.graph.ron` or a `.bt.ron` as a left-to-right
// tree that arranges itself. A pure Engine API client: `ai.brain_read` gives the graph, the order
// and the problems, and is read again whenever a file changes, whoever changed it. Every gesture is
// one `graph.apply` (23b.2), so Undo takes back one gesture.
import { Background, Controls, type Edge, type Node, ReactFlow, type ReactFlowInstance } from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import type { GraphEdit, Library } from "../graph/model";
import { Button } from "../ui/Button";
import "../ui/styles";
import { isTyping } from "../ui/typing";
import { ApplyBrain } from "./ApplyBrain";
import { above, below, type Brain, type BrainGraph, type BrainReading, cardsOf, matches } from "./brain";
import { BrainCard, type CardData, FoldContext, LitContext } from "./BrainCard";
import { BrainDetails } from "./BrainDetails";
import { type Drop, dropAt } from "./drop";
import {
  addGuard,
  addStep,
  canHold,
  type Copied,
  copyCard,
  isGuard,
  moveCard,
  type Outcome,
  pasteCard,
  removeCard,
  removeGuard,
  type Slot,
  slotFor,
} from "./edit";
import { CARD_WIDTH, layout, LOOSE_GAP, type Place } from "./layout";
import { Palette, STEP_DRAG } from "./Palette";
import { useReading } from "./useReading";
import { useWatch } from "./useWatch";
import { litOf, runs } from "./watch";
import { WatchBar } from "./WatchBar";
import { WatchDetails } from "./WatchDetails";

const LOOSE_HEADING = "loose-heading";
const MARK = "drop-mark";
/** What was copied last, in any brain's tab. */
let clipboard: Copied | undefined;

function LooseHeading() {
  return <div className="cn-brain-loose">Linked to nothing: these never run</div>;
}
function DropMark() {
  return <div className="cn-brain-mark" />;
}
const nodeTypes = { card: BrainCard, heading: LooseHeading, mark: DropMark };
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
function toFlow(
  brain: Brain,
  folded: ReadonlySet<string>,
  selected: string | undefined,
  find: string,
  editable: boolean,
) {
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
    draggable: editable,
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
  return { nodes, edges, at };
}

interface Props {
  session: EditorSession;
  /** The `.graph.ron` or `.bt.ron` file. */
  path: string;
  /** Opens the brain's nodes in the graph panel. */
  onOpenGraph: () => void;
  /** Opens another brain (one just converted). */
  onOpenBrain?: (path: string) => void;
  /** Called when an agent's edit changed this brain (its workspace tab shows presence). */
  onAgentEdit?: () => void;
  /** Whether the tab shows: an actor is watched only then. */
  active?: boolean;
  /** The actor picked in the game. */
  watched?: string | undefined;
}

/** The steps the engine knows. */
function useLibrary(session: EditorSession): Library {
  const [library, setLibrary] = useState<Library>({});
  useEffect(() => {
    let stopped = false;
    session.call<{ nodes: Library }>("graph.list_nodes", {}).then(
      (r) => !stopped && setLibrary(r.nodes),
      () => undefined,
    );
    return () => {
      stopped = true;
    };
  }, [session]);
  return library;
}

/** A card being dragged, and where it would land. */
interface Drag {
  id: string;
  x: number;
  y: number;
  drop: Drop | undefined;
}

/** Works out what a gesture does to the brain as it is now. */
type Gesture = (brain: Brain, graph: BrainGraph) => Outcome;

export function BrainPanel(props: Props) {
  const { session, path, onOpenGraph, onOpenBrain, onAgentEdit, active = true, watched } = props;
  const { reading, error, again } = useReading<BrainReading>(session, "ai.brain_read", path, onAgentEdit);
  const library = useLibrary(session);
  const [notice, setNotice] = useState<string>();
  const [drag, setDrag] = useState<Drag>();
  const panel = useRef<HTMLDivElement>(null);
  const queue = useRef<Promise<void>>(Promise.resolve());
  const [flow, setFlow] = useState<ReactFlowInstance<FlowNode>>();
  const [folded, setFolded] = useState(noFolds);
  const [selected, setPicked] = useState<string>();
  // Gestures wait their turn, so each asks which card is picked when it runs.
  const picked = useRef<string>(undefined);
  const setSelected = useCallback((id: string | undefined) => {
    picked.current = id;
    setPicked(id);
  }, []);
  const [query, setQuery] = useState("");
  const [last, setLast] = useState<string>();
  const find = query.trim().toLowerCase();

  const brain = useMemo(() => (reading === undefined ? undefined : cardsOf(reading)), [reading]);
  const drawn = useMemo(
    () => (brain === undefined ? undefined : toFlow(brain, folded, selected, find, reading?.editable === true)),
    [brain, folded, selected, find, reading?.editable],
  );
  const watch = useWatch(session, path, active, watched);
  // Actors number their steps as the brain they run does, not as it was edited since.
  const [ran, setRan] = useState<readonly string[]>();
  if (reading?.play === "current" && ran !== reading.order) setRan(reading.order);
  const lit = useMemo(
    () =>
      brain === undefined || ran === undefined || watch.frame === undefined || !watch.there
        ? undefined
        : litOf(watch.frame, brain, ran),
    [brain, ran, watch.frame, watch.there],
  );
  // A card just added, moved or pasted comes into view if it isn't.
  const canvas = useRef<HTMLDivElement>(null);
  const show = useRef<string>(undefined);
  useEffect(() => {
    const place = drawn?.at[show.current ?? ""];
    const frame = canvas.current?.getBoundingClientRect();
    if (place === undefined || frame === undefined || flow === undefined) return;
    show.current = undefined;
    const from = flow.flowToScreenPosition({ x: place.x, y: place.y });
    const to = flow.flowToScreenPosition({ x: place.x + CARD_WIDTH, y: place.y + place.height });
    const inside = from.x >= frame.left && from.y >= frame.top && to.x <= frame.right && to.y <= frame.bottom;
    if (!inside) void flow.fitView({ ...FIT, duration: 200 });
  }, [drawn, flow]);

  const empty = brain !== undefined && Object.keys(brain.cards).length === 0;
  const wasEmpty = useRef(false);
  useEffect(() => {
    // The first card of a new brain comes into view.
    if (wasEmpty.current && !empty) void flow?.fitView(FIT);
    wasEmpty.current = empty;
  }, [empty, flow]);

  /** Does one gesture, after those before it, to the brain as the engine has it by then. */
  const act = useCallback(
    (gesture: Gesture) => {
      const run = async () => {
        try {
          const now = await session.call<BrainReading>("ai.brain_read", { path });
          const outcome = gesture(cardsOf(now), now.graph);
          setNotice("refused" in outcome ? outcome.refused : undefined);
          if ("refused" in outcome) return;
          if (outcome.edits.length > 0)
            await session.call("graph.apply", { path, edits: outcome.edits, actor: EDITOR_ACTOR });
          if (outcome.select !== undefined) {
            show.current = outcome.select;
            setSelected(outcome.select);
          }
        } catch (e) {
          setNotice(e instanceof Error ? e.message : String(e));
        }
      };
      queue.current = queue.current.then(run);
    },
    [session, path, setSelected],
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

  const editable = reading.editable;
  const card = brain.cards[selected ?? ""];
  const cardIn = (b: Brain) => b.cards[picked.current ?? ""];
  const add = (op: string, slot?: Slot) =>
    act((b, g) => {
      const on = cardIn(b);
      if (!isGuard(library[op])) return addStep(b, g, library, op, slot ?? slotFor(b, g, library, on));
      return on === undefined ? { refused: "Pick the step it goes on top of first." } : addGuard(g, library, op, on);
    });
  const remove = () => act((b, g) => removeCard(b, g, picked.current ?? ""));
  const copy = () => {
    if (selected !== undefined) clipboard = copyCard(brain, reading.graph, selected) ?? clipboard;
  };
  const paste = () => {
    const copied = clipboard;
    if (copied !== undefined) act((b, g) => pasteCard(b, g, library, copied, slotFor(b, g, library, cardIn(b))));
  };
  /** Moves the picked card one place up (-1) or down (1) among its neighbours. */
  const shift = (by: -1 | 1) =>
    act((b, g) => {
      const on = cardIn(b);
      const siblings = b.cards[on?.parent ?? ""]?.children ?? [];
      const index = siblings.indexOf(on?.id ?? "");
      if (on?.parent === undefined || index + by < 0 || index + by >= siblings.length) return { edits: [] };
      return moveCard(b, g, library, on.id, { parent: on.parent, index: by < 0 ? index - 1 : index + 2 });
    });
  const keys = (e: React.KeyboardEvent) => {
    if (!editable || isTyping(e.nativeEvent)) return;
    const mod = e.metaKey || e.ctrlKey;
    const key = e.key.toLowerCase();
    const run =
      key === "delete" || key === "backspace"
        ? remove
        : mod && key === "c"
          ? copy
          : mod && key === "x"
            ? () => (copy(), remove())
            : mod && key === "v"
              ? paste
              : e.altKey && key === "arrowup"
                ? () => shift(-1)
                : e.altKey && key === "arrowdown"
                  ? () => shift(1)
                  : undefined;
    if (run === undefined) return;
    e.preventDefault();
    run();
  };
  const convert = () =>
    void session.call<{ path: string }>("ai.convert", { path }).then(
      (made) => onOpenBrain?.(made.path),
      (e: unknown) => setNotice(e instanceof Error ? e.message : String(e)),
    );

  const holds = (id: string) => canHold(reading.graph, library, id);
  const whereIs = (id: string, x: number, y: number) => {
    const height = drawn.at[id]?.height ?? 0;
    return dropAt(brain, drawn.at, holds, id, { x: x + CARD_WIDTH / 2, y: y + height / 2 });
  };
  const nodes: FlowNode[] =
    drag === undefined
      ? drawn.nodes
      : drawn.nodes.map((n) =>
          n.id === drag.id
            ? { ...n, position: { x: drag.x, y: drag.y }, zIndex: 1500, className: "cn-brain-dragged" }
            : n,
        );
  if (drag?.drop !== undefined)
    nodes.push({
      id: MARK,
      type: "mark",
      data: {},
      // Over the picked card, which React Flow lifts by 1000.
      zIndex: 3000,
      selectable: false,
      ...box({ x: drag.drop.mark.x, y: drag.drop.mark.y - 2, height: 4 }),
    });
  const edges = drawn.edges.map((e) => {
    const to = brain.cards[e.target];
    return to !== undefined && runs(to, lit) ? { ...e, className: "cn-brain-link cn-brain-lit", zIndex: 1 } : e;
  });
  const dropStep = (e: React.DragEvent) => {
    const op = e.dataTransfer.getData(STEP_DRAG);
    const at = flow?.screenToFlowPosition({ x: e.clientX, y: e.clientY });
    if (op === "" || at === undefined) return;
    e.preventDefault();
    const over = Object.keys(drawn.at).find((id) => {
      const p = drawn.at[id];
      return p && at.x >= p.x && at.x <= p.x + CARD_WIDTH && at.y >= p.y && at.y <= p.y + p.height;
    });
    if (isGuard(library[op])) {
      act((b, g) => {
        const on = b.cards[over ?? ""];
        return on === undefined ? { refused: "Drop it on the step it goes on top of." } : addGuard(g, library, op, on);
      });
      return;
    }
    const slot = dropAt(brain, drawn.at, holds, "", at);
    if (slot !== undefined || empty) add(op, slot ?? { parent: undefined, index: 0 });
  };

  return (
    <div className="cn-graph" aria-label={`Behavior: ${path}`} role="group" ref={panel} tabIndex={-1} onKeyDown={keys}>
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
        {editable && <Button onClick={onOpenGraph}>Edit as graph</Button>}
        <ApplyBrain
          session={session}
          path={path}
          play={reading.play ?? "none"}
          broken={wrong > 0}
          onStart={() => setNotice(undefined)}
          onDone={(message) => {
            setNotice(message);
            again?.();
          }}
        />
      </div>
      <WatchBar watch={watch} known={ran !== undefined} />
      {!editable && (
        <p className="cn-brain-banner">
          This text file opens to look at. Convert makes a graph from it that can be edited, and keeps this one.{" "}
          <Button onClick={convert}>Convert</Button>
        </p>
      )}
      {notice !== undefined && (
        <p className="cn-brain-banner" role="status">
          {notice} <Button onClick={() => setNotice(undefined)}>OK</Button>
        </p>
      )}
      {[...(error === undefined ? [] : [error]), ...(empty ? [] : brain.problems)].map((p) => (
        <p key={p} className="cn-brain-banner cn-graph-error" role="alert">
          {p}
        </p>
      ))}
      <div className="cn-brain-body" data-editable={editable}>
        {editable && <Palette library={library} onAdd={add} />}
        <div
          className="cn-graph-canvas"
          ref={canvas}
          onDragOver={(e) => {
            if (!editable || !e.dataTransfer.types.includes(STEP_DRAG)) return;
            e.preventDefault();
            e.dataTransfer.dropEffect = "copy";
          }}
          onDrop={dropStep}
        >
          {empty && (
            <p className="cn-brain-empty">
              Nothing here yet. Pick a first step on the left, such as “Selector”, which tries steps until one works.
            </p>
          )}
          <FoldContext.Provider value={fold}>
            <LitContext.Provider value={lit}>
              <ReactFlow<FlowNode>
                onInit={setFlow}
                nodes={nodes}
                edges={edges}
                nodeTypes={nodeTypes}
                colorMode="dark"
                fitView
                fitViewOptions={FIT}
                minZoom={0.1}
                nodesConnectable={false}
                deleteKeyCode={null}
                nodeDragThreshold={4}
                onNodeDrag={(_, node) => {
                  const { x, y } = node.position;
                  setDrag({ id: node.id, x, y, drop: whereIs(node.id, x, y) });
                }}
                onNodeDragStop={(_, node) => {
                  setDrag(undefined);
                  const drop = whereIs(node.id, node.position.x, node.position.y);
                  if (drop !== undefined) act((b, g) => moveCard(b, g, library, node.id, drop));
                }}
                onNodeClick={(_, node) => {
                  panel.current?.focus();
                  setSelected(node.type === "card" ? node.id : undefined);
                }}
                onPaneClick={() => {
                  panel.current?.focus();
                  setSelected(undefined);
                }}
              >
                <Background gap={20} size={1.6} />
                <Controls showInteractive={false} />
              </ReactFlow>
            </LitContext.Provider>
          </FoldContext.Provider>
          <div className="cn-graph-check" data-ok={wrong === 0} role="status">
            {wrong === 0
              ? `${reading.order.length} steps, no problems`
              : `${wrong} ${wrong === 1 ? "problem" : "problems"}`}
          </div>
        </div>
        <BrainDetails
          session={session}
          path={path}
          graph={reading.graph}
          card={card}
          watched={
            lit !== undefined &&
            watch.frame !== undefined &&
            ran !== undefined && (
              <WatchDetails
                frame={watch.frame}
                brain={brain}
                order={ran}
                names={watch.names}
                onPick={(id) => {
                  show.current = id;
                  setSelected(id);
                }}
              />
            )
          }
          editing={
            !editable
              ? undefined
              : {
                  library,
                  onEdit: (edits: GraphEdit[]) => act(() => ({ edits })),
                  onRemoveGuard: (guard) => act((_, g) => removeGuard(g, guard)),
                  actions: (
                    <>
                      <Button title="⌥↑" onClick={() => shift(-1)}>
                        Up
                      </Button>
                      <Button title="⌥↓" onClick={() => shift(1)}>
                        Down
                      </Button>
                      <Button title="⌘C" onClick={copy}>
                        Copy
                      </Button>
                      <Button title="⌘V" onClick={paste}>
                        Paste
                      </Button>
                      <Button variant="danger" title="Delete" onClick={remove}>
                        Delete
                      </Button>
                    </>
                  ),
                }
          }
        />
      </div>
    </div>
  );
}

const byNumber = (a: { step: { number?: number } }, b: { step: { number?: number } }) =>
  (a.step.number ?? Infinity) - (b.step.number ?? Infinity) || 0;
