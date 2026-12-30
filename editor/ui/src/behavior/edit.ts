// What each gesture on a brain does to its graph (M23b 23b.2, ADR-0304 E5): `graph.apply` edits,
// one list per undo step. Pure: the engine applies them, checks the brain and keeps the history.
import type { GraphEdit, Library, Literal, NodeDef } from "../graph/model";
import { below, type Brain, type BrainGraph, type Card, type Part } from "./brain";
import { literalText } from "./words";

const ROOT = "behavior.root";
const OPTION = "behavior.option";
const UTILITY = "behavior.utility";
const RANDOM = "behavior.random";

/** Where a card goes: under `parent` (none: the first step), before the child now at `index`. */
export interface Slot {
  parent: string | undefined;
  index: number;
}

/** Edits, or why there are none. */
export type Outcome = { edits: GraphEdit[]; select?: string } | { refused: string };

/** A fresh UUIDv7, as the engine names nodes. */
export function freshId(now: number = Date.now()): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  for (let i = 0; i < 6; i++) bytes[i] = Math.floor(now / 256 ** (5 - i)) % 256;
  bytes[6] = ((bytes[6] ?? 0) & 0x0f) | 0x70;
  bytes[8] = ((bytes[8] ?? 0) & 0x3f) | 0x80;
  const hex = [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
  return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join("-");
}

/** Whether a node of this kind runs any number of children. */
export const takesChildren = (def: NodeDef | undefined): boolean => def?.exec_out.includes("child0") === true;
/** Whether it goes on top of one step. */
export const isGuard = (def: NodeDef | undefined): boolean =>
  def?.exec_out.length === 1 && def.exec_out[0] === "child" && !def.event;

/** What starts a new step off, so that it works before anyone sets it up. */
const STARTS: Record<string, Literal> = {
  seconds: { Float: 1 },
  radius: { Float: 5 },
  min: { Float: 2 },
  max: { Float: 5 },
  distance: { Float: 10 },
};

const topOf = (card: Card): string => card.guards[0]?.id ?? card.id;

/** The nodes that hang from `node`, in order, with the links that hold them. */
function hanging(graph: BrainGraph, node: string) {
  const links = graph.exec.filter(([from, pin]) => from === node && /^child\d*$/.test(pin));
  return links.sort((a, b) => Number(a[1].slice(5) || 0) - Number(b[1].slice(5) || 0));
}

const link = (from: string, from_pin: string, to: string): GraphEdit => ({
  ConnectExec: { from, from_pin, to, to_pin: "in" },
});
const unlink = ([from, from_pin, to, to_pin]: [string, string, string, string]): GraphEdit => ({
  DisconnectExec: { from, from_pin, to, to_pin },
});
const setText = (node: string, pin: string, text: string): GraphEdit => ({
  SetValue: { node, pin, value: { Text: text } },
});

const rootOf = (graph: BrainGraph) => Object.keys(graph.nodes).find((id) => graph.nodes[id]?.op === ROOT);

/** A random step's chances, if it has one for each child. */
function chances(graph: BrainGraph, node: string, count: number): string[] | undefined {
  const input = graph.nodes[node]?.op === RANDOM ? graph.nodes[node]?.inputs["weights"] : undefined;
  if (input === undefined || !("Value" in input)) return undefined;
  const all = literalText(input.Value)
    .split(",")
    .map((w) => w.trim());
  return all.length === count ? all : undefined;
}

/** Hangs exactly `children` from `node`; a random step's chances stay with their children. */
function rehang(graph: BrainGraph, node: string, children: string[], carried?: ReadonlyMap<string, string>) {
  const now = hanging(graph, node);
  const edits = now.map(unlink);
  const many = graph.nodes[node]?.op !== ROOT && !now.some(([, pin]) => pin === "child");
  children.forEach((id, i) => edits.push(link(node, many ? `child${i}` : "child", id)));
  const were = chances(graph, node, now.length);
  if (were !== undefined && children.length > 0) {
    const of = new Map(now.map(([, , id], i) => [id, were[i] ?? "1"]));
    const next = children.map((id) => of.get(id) ?? carried?.get(id) ?? "1").join(", ");
    if (next !== were.join(", ")) edits.push(setText(node, "weights", next));
  }
  return edits;
}

/** Nodes only `ids` use: their curves and values, however far back. */
function onlyFeeding(graph: BrainGraph, ids: readonly string[]): string[] {
  const gone = new Set(ids);
  for (;;) {
    const feeds = (id: string, by: (user: string) => boolean) =>
      Object.entries(graph.nodes).some(
        ([user, n]) => by(user) && Object.values(n.inputs).some((i) => "Link" in i && i.Link[0] === id),
      );
    const more = Object.keys(graph.nodes).filter(
      (id) => !gone.has(id) && feeds(id, (u) => gone.has(u)) && !feeds(id, (u) => !gone.has(u)),
    );
    if (more.length === 0) return [...gone].slice(ids.length);
    more.forEach((id) => gone.add(id));
  }
}

const removal = (graph: BrainGraph, ids: readonly string[]): GraphEdit[] =>
  [...ids, ...onlyFeeding(graph, ids)].map((id) => ({ RemoveNode: { id } }));

/** The nodes of `id`'s whole branch, guards included. */
const branch = (brain: Brain, id: string): string[] =>
  [id, ...below(brain.cards, id)].flatMap((c) => {
    const card = brain.cards[c];
    return card === undefined ? [] : [...card.guards.map((g) => g.id), card.id];
  });

/** A new node with what it needs to start. */
function newNode(id: string, op: string, def: NodeDef | undefined): GraphEdit[] {
  const needed = (def?.inputs ?? []).filter((pin) => pin.required && STARTS[pin.name] !== undefined);
  const values = needed.map((pin) => ({
    SetValue: { node: id, pin: pin.name, value: STARTS[pin.name] as Literal },
  }));
  return [{ AddNode: { id, op, at: null } }, ...values];
}

/** An option of a utility step, around `child`. */
function optionAround(child: string, name: string): { id: string; edits: GraphEdit[] } {
  const id = freshId();
  const edits = [...newNode(id, OPTION, undefined), setText(id, "name", name), link(id, "child", child)];
  return { id, edits };
}

/** Whether steps can hang from `parent`. */
export function canHold(graph: BrainGraph, library: Library, parent: string): boolean {
  return takesChildren(library[graph.nodes[parent]?.op ?? ""]);
}

/** Hangs `top` in `slot`. */
function hangIn(graph: BrainGraph, slot: Slot, top: string, carried?: ReadonlyMap<string, string>): GraphEdit[] {
  if (slot.parent === undefined) {
    const root = rootOf(graph);
    if (root !== undefined) return rehang(graph, root, [top]);
    const id = freshId();
    return [{ AddNode: { id, op: ROOT, at: null } }, link(id, "child", top)];
  }
  const children = hanging(graph, slot.parent).map(([, , id]) => id);
  children.splice(slot.index, 0, top);
  return rehang(graph, slot.parent, children, carried);
}

/** Why `slot` can't take a step, if it can't. */
function closed(brain: Brain, graph: BrainGraph, library: Library, slot: Slot): string | undefined {
  if (slot.parent === undefined)
    return brain.root === undefined ? undefined : "This brain has a first step already. Add steps under it.";
  return canHold(graph, library, slot.parent) ? undefined : "That step does one thing, so no steps go under it.";
}

const nameFor = (brain: Brain, id: string) => {
  const step = brain.cards[id]?.step;
  return step?.name ?? step?.words ?? "option";
};

/** Adds a new step in `slot`. */
export function addStep(brain: Brain, graph: BrainGraph, library: Library, op: string, slot: Slot): Outcome {
  const why = closed(brain, graph, library, slot);
  if (why !== undefined) return { refused: why };
  const id = freshId();
  const edits = newNode(id, op, library[op]);
  let top = id;
  if (slot.parent !== undefined && graph.nodes[slot.parent]?.op === UTILITY) {
    const option = optionAround(id, `option ${slot.index + 1}`);
    edits.push(...option.edits);
    top = option.id;
  }
  return { edits: [...edits, ...hangIn(graph, slot, top)], select: id };
}

/** Puts a condition or limit on top of a card, just above its step. */
export function addGuard(graph: BrainGraph, library: Library, op: string, card: Card): Outcome {
  const id = freshId();
  const held = graph.exec.find(([, pin, to]) => to === card.id && /^child\d*$/.test(pin));
  const edits = newNode(id, op, library[op]);
  if (held !== undefined) edits.push(unlink(held), link(held[0], held[1], id));
  return { edits: [...edits, link(id, "child", card.id)], select: card.id };
}

/** Takes a condition or limit off its card; the step stays. */
export function removeGuard(graph: BrainGraph, guard: Part): Outcome {
  if (guard.op === OPTION) return { refused: "Steps under “Pick what scores best” each need their option." };
  const held = graph.exec.find(([, pin, to]) => to === guard.id && /^child\d*$/.test(pin));
  const child = hanging(graph, guard.id)[0]?.[2];
  const edits = removal(graph, [guard.id]);
  if (held !== undefined && child !== undefined) edits.push(link(held[0], held[1], child));
  return { edits };
}

/** The node a card hangs from (its parent's step, or the root), and where it hangs. */
function holderOf(graph: BrainGraph, card: Card) {
  const top = topOf(card);
  const held = graph.exec.find(([, pin, to]) => to === top && /^child\d*$/.test(pin));
  if (held === undefined) return undefined;
  const siblings = hanging(graph, held[0]).map(([, , id]) => id);
  return { node: held[0], siblings, index: siblings.indexOf(top) };
}

/** Removes a card and everything under it. Nothing is picked after, so a second Delete does nothing. */
export function removeCard(brain: Brain, graph: BrainGraph, id: string): Outcome {
  const card = brain.cards[id];
  if (card === undefined) return { edits: [] };
  const holder = holderOf(graph, card);
  const rest = holder?.siblings.filter((s) => s !== topOf(card)) ?? [];
  const hang = holder === undefined ? [] : rehang(graph, holder.node, rest);
  return { edits: [...hang, ...removal(graph, branch(brain, id))] };
}

/** Moves a card, with its branch, to `slot` (`index` counts it where it is now). */
export function moveCard(brain: Brain, graph: BrainGraph, library: Library, id: string, slot: Slot): Outcome {
  const card = brain.cards[id];
  if (card === undefined) return { edits: [] };
  if (slot.parent !== undefined && [id, ...below(brain.cards, id)].includes(slot.parent))
    return { refused: "A step can't go under itself." };
  const holder = holderOf(graph, card);
  const top = topOf(card);
  if (holder !== undefined && holder.node === slot.parent) {
    const next = holder.siblings.filter((s) => s !== top);
    next.splice(slot.index - (slot.index > holder.index ? 1 : 0), 0, top);
    return next.indexOf(top) === holder.index
      ? { edits: [], select: id }
      : { edits: rehang(graph, holder.node, next), select: id };
  }
  const why = closed(brain, graph, library, slot);
  if (why !== undefined) return { refused: why };
  const edits: GraphEdit[] = [];
  const weight = holder && chances(graph, holder.node, holder.siblings.length)?.[holder.index];
  if (holder !== undefined)
    edits.push(
      ...rehang(
        graph,
        holder.node,
        holder.siblings.filter((s) => s !== top),
      ),
    );
  // A scored option means something only under a step that picks by score.
  let moved = top;
  const scored = slot.parent !== undefined && graph.nodes[slot.parent]?.op === UTILITY;
  const isOption = graph.nodes[top]?.op === OPTION;
  if (isOption && !scored) {
    moved = card.guards[1]?.id ?? card.id;
    edits.push(...removal(graph, [top]));
  } else if (!isOption && scored) {
    const option = optionAround(top, nameFor(brain, id));
    edits.push(...option.edits);
    moved = option.id;
  }
  const carried = weight === undefined ? undefined : new Map([[moved, weight]]);
  return { edits: [...edits, ...hangIn(graph, slot, moved, carried)], select: id };
}

/** Steps copied from a brain, whole: nodes, links, names and the keys they use. */
export interface Copied {
  top: string;
  step: string;
  graph: Pick<BrainGraph, "nodes" | "exec" | "labels" | "variables">;
}

/** Copies a card and everything under it. */
export function copyCard(brain: Brain, graph: BrainGraph, id: string): Copied | undefined {
  const card = brain.cards[id];
  if (card === undefined) return undefined;
  const steps = branch(brain, id);
  const ids = new Set([...steps, ...onlyFeeding(graph, steps)]);
  // A value that others use too is copied as well.
  for (const from of ids)
    for (const input of Object.values(graph.nodes[from]?.inputs ?? {})) if ("Link" in input) ids.add(input.Link[0]);
  const kept = <T>(all: Record<string, T> = {}) => Object.fromEntries(Object.entries(all).filter(([n]) => ids.has(n)));
  const nodes = kept(graph.nodes);
  const said = new Set(
    Object.values(nodes).flatMap((n) => [
      n.op.replace(/^var\.get\./, ""),
      ...Object.values(n.inputs).flatMap((i) => ("Value" in i && "Text" in i.Value ? [i.Value.Text] : [])),
    ]),
  );
  return {
    top: topOf(card),
    step: id,
    graph: structuredClone({
      nodes,
      exec: graph.exec.filter(([from, , to]) => ids.has(from) && ids.has(to)),
      labels: kept(graph.labels),
      variables: (graph.variables ?? []).filter((v) => said.has(v.name)),
    }),
  };
}

/** Adds a copy of `copied` in `slot`, with fresh ids and any key this brain lacks. */
export function pasteCard(brain: Brain, graph: BrainGraph, library: Library, copied: Copied, slot: Slot): Outcome {
  const why = closed(brain, graph, library, slot);
  if (why !== undefined) return { refused: why };
  const from = copied.graph;
  const scored = slot.parent !== undefined && graph.nodes[slot.parent]?.op === UTILITY;
  const isOption = from.nodes[copied.top]?.op === OPTION;
  const dropped =
    isOption && !scored ? new Set([copied.top, ...onlyFeeding(from as BrainGraph, [copied.top])]) : new Set();
  const below = from.exec.find(([node]) => node === copied.top)?.[2];
  const ids = new Map(
    Object.keys(from.nodes)
      .filter((id) => !dropped.has(id))
      .map((id) => [id, freshId()]),
  );
  const to = (id: string) => ids.get(id) ?? id;
  const edits: GraphEdit[] = [];
  const have = new Set((graph.variables ?? []).map((v) => v.name));
  for (const v of from.variables ?? [])
    if (!have.has(v.name)) edits.push({ SetVariable: { name: v.name, ty: v.ty, default: null } });
  for (const id of ids.keys()) edits.push({ AddNode: { id: to(id), op: from.nodes[id]?.op ?? "", at: null } });
  for (const id of ids.keys()) {
    for (const [pin, input] of Object.entries(from.nodes[id]?.inputs ?? {}))
      edits.push(
        "Value" in input
          ? { SetValue: { node: to(id), pin, value: input.Value } }
          : { Connect: { from: to(input.Link[0]), from_pin: input.Link[1], to: to(id), to_pin: pin } },
      );
    const label = from.labels?.[id];
    if (label) edits.push({ SetLabel: { node: to(id), name: label.name ?? "", note: label.note ?? "" } });
  }
  for (const [a, from_pin, b, to_pin] of from.exec)
    if (ids.has(a) && ids.has(b)) edits.push({ ConnectExec: { from: to(a), from_pin, to: to(b), to_pin } });
  let top = to(isOption && !scored && below !== undefined ? below : copied.top);
  if (scored && !isOption) {
    const option = optionAround(top, `option ${slot.index + 1}`);
    edits.push(...option.edits);
    top = option.id;
  }
  return { edits: [...edits, ...hangIn(graph, slot, top)], select: to(copied.step) };
}

/** Names a step and notes something about it. */
export const setLabel = (node: string, name: string, note: string): GraphEdit => ({ SetLabel: { node, name, note } });

/** Reads what someone typed for a pin of type `ty`: a value, or why it isn't one. */
export function readValue(ty: string, text: string): { value: Literal } | { wrong: string } {
  const typed = text.trim();
  const number = Number(typed);
  switch (ty) {
    case "f32":
      return typed !== "" && Number.isFinite(number) ? { value: { Float: number } } : { wrong: "This is a number." };
    case "i32":
      return typed !== "" && Number.isInteger(number) && Math.abs(number) < 2 ** 31
        ? { value: { Int: number } }
        : { wrong: "This is a whole number." };
    case "bool":
      return { value: { Bool: typed === "true" } };
    default:
      return { value: { Text: typed } };
  }
}

/** Where a step picked from the palette or pasted goes: under `card` if it takes steps, else after it. */
export function slotFor(brain: Brain, graph: BrainGraph, library: Library, card: Card | undefined): Slot {
  const at = card ?? brain.cards[brain.root ?? ""];
  if (at === undefined) return { parent: undefined, index: 0 };
  if (canHold(graph, library, at.id)) return { parent: at.id, index: at.children.length };
  const siblings = brain.cards[at.parent ?? ""]?.children ?? [];
  return { parent: at.parent, index: siblings.indexOf(at.id) + 1 };
}
