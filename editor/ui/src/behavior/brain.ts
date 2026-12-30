// A brain as cards (M23b 23b.1, ADR-0304): `ai.brain_read`'s graph with each step's conditions and
// limits folded onto the card they guard. The engine numbers the steps; this only shows them.
import type { Diagnostic, GraphJson } from "../graph/model";
import type { NodeFamily } from "../theme/tokens";
import { literalText, opName, wordsOf } from "./words";

/** A brain's graph: nodes by id, and the names and notes some have. */
export interface BrainGraph extends GraphJson {
  labels?: Record<string, { name?: string; note?: string }>;
  variables?: { name: string; ty: string }[];
}

/** `ai.brain_read`'s answer. */
export interface BrainReading {
  graph: BrainGraph;
  /** Node ids in the order they are tried: an index is the number `ai.history` gives a step. */
  order: string[];
  problems: Diagnostic[];
  editable: boolean;
  play?: InPlay;
}

/** What actors in play run: not this brain, this brain as it is, or an older version. */
export type InPlay = "none" | "current" | "older";

/** One node on a card: the step itself, or a condition or limit on top of it. */
export interface Part {
  id: string;
  /** The engine's number; none for a utility option, or a step linked to nothing. */
  number?: number;
  op: string;
  /** What it does, in plain words. */
  words: string;
  name?: string;
  note?: string;
}

/** A card: a step, with what guards it on top (outermost first). */
export interface Card {
  /** The step's node id. */
  id: string;
  step: Part;
  guards: Part[];
  children: string[];
  parent?: string;
  problems: string[];
}

/** A brain's cards. */
export interface Brain {
  cards: Record<string, Card>;
  /** The first step; none in an empty brain. */
  root?: string;
  /** Steps linked to nothing, which never run (each the top of its own small tree). */
  loose: string[];
  /** Problems that belong to no card. */
  problems: string[];
}

/** Nodes with one child that only say when or for how long it runs. */
const GUARDS = new Set([
  "behavior.condition",
  "behavior.cooldown",
  "behavior.loop",
  "behavior.time_limit",
  "behavior.take_turn",
  "behavior.take_place",
  "behavior.inverter",
  "behavior.option",
]);
const ROOT = "behavior.root";
const childNumber = (pin: string) => Number(/^child(\d*)$/.exec(pin)?.[1] || 0);

/** Every node's children, in order. */
function childrenOf(graph: BrainGraph): Map<string, string[]> {
  const links = graph.exec.filter(([, pin, to]) => /^child\d*$/.test(pin) && graph.nodes[to] !== undefined);
  links.sort((a, b) => childNumber(a[1]) - childNumber(b[1]));
  const children = new Map<string, string[]>();
  for (const [from, , to] of links) children.set(from, [...(children.get(from) ?? []), to]);
  return children;
}

/** The nodes whose values feed `ids`, however far back. */
function feeding(graph: BrainGraph, ids: readonly string[]): string[] {
  const seen = new Set<string>();
  const next = [...ids];
  for (let id = next.pop(); id !== undefined; id = next.pop())
    for (const input of Object.values(graph.nodes[id]?.inputs ?? {}))
      if ("Link" in input && !seen.has(input.Link[0])) {
        seen.add(input.Link[0]);
        next.push(input.Link[0]);
      }
  return [...seen];
}

const problemText = (d: Diagnostic) => (d.suggestion ? `${d.message}. ${d.suggestion}` : d.message);

/** The cards of the brain `ai.brain_read` gave. */
export function cardsOf({ graph, order, problems }: Pick<BrainReading, "graph" | "order" | "problems">): Brain {
  const children = childrenOf(graph);
  const numbers = new Map(order.map((id, i) => [id, i]));
  const cards: Record<string, Card> = {};
  const placed = new Set<string>();

  const part = (id: string): Part => {
    const { op, inputs } = graph.nodes[id] ?? { op: "", inputs: {} };
    const label = graph.labels?.[id];
    const number = numbers.get(id);
    const option = op === "behavior.option" ? inputs["name"] : undefined;
    const words = option !== undefined && "Value" in option ? `“${literalText(option.Value)}”` : wordsOf(op, inputs);
    return {
      id,
      op,
      words,
      ...(number === undefined ? {} : { number }),
      ...(label?.name ? { name: label.name } : {}),
      ...(label?.note ? { note: label.note } : {}),
    };
  };
  /** Makes the card at the top of `from`'s subtree, and all below it. */
  const place = (from: string, parent?: string): string | undefined => {
    const guards: Part[] = [];
    let id = from;
    for (;;) {
      if (placed.has(id)) return undefined;
      placed.add(id);
      const [only, more] = children.get(id) ?? [];
      if (!GUARDS.has(graph.nodes[id]?.op ?? "") || only === undefined || more !== undefined || placed.has(only)) break;
      guards.push(part(id));
      id = only;
    }
    const card: Card = {
      id,
      step: part(id),
      guards,
      children: [],
      problems: [],
      ...(parent === undefined ? {} : { parent }),
    };
    cards[id] = card;
    for (const child of children.get(id) ?? []) {
      const made = place(child, id);
      if (made !== undefined) card.children.push(made);
    }
    return id;
  };

  const start = Object.keys(graph.nodes).find((id) => graph.nodes[id]?.op === ROOT);
  const first = start === undefined ? undefined : children.get(start)?.[0];
  const root = first === undefined ? undefined : place(first);
  if (start !== undefined) placed.add(start);

  // Whatever is left feeds a card's values, or is linked to nothing.
  const linked = new Set([...children.values()].flat());
  const used = new Set(feeding(graph, Object.keys(graph.nodes)));
  const rest = () => Object.keys(graph.nodes).filter((id) => !placed.has(id));
  const tops = rest().filter((id) => !linked.has(id) && !used.has(id));
  const loose = tops.map((id) => place(id)).filter((id) => id !== undefined);
  // Steps that only lead round to each other have no top: start anywhere.
  for (const id of rest())
    if (!used.has(id) && !placed.has(id)) {
      const made = place(id);
      if (made !== undefined) loose.push(made);
    }

  const cardOfNode = new Map<string, Card>();
  for (const card of Object.values(cards)) {
    const own = [...card.guards.map((g) => g.id), card.id];
    for (const id of [...feeding(graph, own), ...own]) cardOfNode.set(id, card);
  }
  const homeless: string[] = [];
  for (const d of problems) (cardOfNode.get(d.node_id ?? "")?.problems ?? homeless).push(problemText(d));
  return { cards, loose, problems: homeless, ...(root === undefined ? {} : { root }) };
}

/** A card's title: its name, else what it does. */
export const titleOf = (card: Card): string => card.step.name ?? card.step.words;

/** A step's colour: choosing, doing in order, or doing something. */
export function colourOf(op: string): NodeFamily {
  if (["behavior.selector", "behavior.random", "behavior.utility"].includes(op)) return "flow";
  if (["behavior.sequence", "behavior.parallel"].includes(op)) return "math";
  if (GUARDS.has(op)) return "variable";
  return op.startsWith("behavior.") ? "behavior" : "other";
}

/** Whether `card` has `text` (lower case) in its names, words, notes or kinds. */
export function matches(card: Card, text: string): boolean {
  const parts = [card.step, ...card.guards];
  return parts.some((p) =>
    [p.name, p.note, p.words, opName(p.op), p.number?.toString()].some((t) => t?.toLowerCase().includes(text)),
  );
}

/** Every card below `id`. */
export function below(cards: Brain["cards"], id: string): string[] {
  return (cards[id]?.children ?? []).flatMap((child) => [child, ...below(cards, child)]);
}

/** The cards above `id`, nearest first. */
export function above(cards: Brain["cards"], id: string): string[] {
  const parent = cards[id]?.parent;
  return parent === undefined ? [] : [parent, ...above(cards, parent)];
}
