// The Animation Blueprint's AnimGraph (M20 20.12, ADR-0422): an `.animgraph.ron` as cards and
// wires, and the `AnimGraphEdit`s a gesture makes. Edits go to the engine (`animgraph.apply`), which
// writes a graph even while it doesn't validate yet; this model refuses what the engine would
// (loops, a node played twice) so a wire that can't be made is never drawn.
import dagre from "@dagrejs/dagre";
import type { Edge, Node } from "@xyflow/react";

import type { AnimGraph as AnimGraphJson, AnimNode, Parameter } from "../api/generated/AnimGraph";
import type { AnimGraphEdit } from "../api/generated/MethodAnimgraphApplyParams";
import type { AnimGraphDiagnostic } from "../api/generated/MethodAnimgraphApplyResult";

export type { AnimGraphDiagnostic, AnimGraphEdit, AnimGraphJson, AnimNode, Parameter };

/** A graph as the editor holds it: every field present, positions as `[x, y]`. */
export interface AnimGraph {
  parameters: Record<string, Parameter>;
  nodes: Record<string, AnimNode>;
  root: string;
  layout: Record<string, [number, number]>;
}

/** `animgraph.read`'s graph, with its defaulted fields filled in. */
export function fromJson(json: AnimGraphJson): AnimGraph {
  const layout: Record<string, [number, number]> = {};
  for (const [k, v] of Object.entries(json.layout ?? {})) {
    const [x, y] = v as unknown as number[];
    if (typeof x === "number" && typeof y === "number") layout[k] = [x, y];
  }
  return { parameters: json.parameters ?? {}, nodes: json.nodes ?? {}, root: json.root ?? "", layout };
}

/** An `[x, y]` for an edit (the generated type can't spell a pair). */
const pair = (x: number, y: number) => [Math.round(x), Math.round(y)] as unknown as never[];

/** The Output Pose card's id: never a node name (names are letters, digits, `_` and `-`). */
export const OUTPUT = "output:";

export type Variant =
  "Clip" | "Blend2" | "BlendN" | "OneShot" | "TimeScale" | "TimeSeek" | "Transition" | "StateMachine";

/** Each node kind in Unreal's words (the UI's; files and the API keep ours). */
export const LABELS: Record<Variant, string> = {
  Clip: "Sequence Player",
  Blend2: "Blend",
  BlendN: "Blend Multi",
  OneShot: "OneShot",
  TimeScale: "TimeScale",
  TimeSeek: "TimeSeek",
  Transition: "Blend Poses by Int",
  StateMachine: "State Machine",
};

/** What the palette offers, in Unreal's order of use. */
export const PALETTE: readonly { variant: Variant; doc: string }[] = [
  { variant: "StateMachine", doc: "States, and the transitions between them." },
  { variant: "Clip", doc: "Plays one animation." },
  { variant: "Blend2", doc: "Blends two poses by a float parameter." },
  { variant: "BlendN", doc: "Blends any number of poses, each by its own float parameter." },
  { variant: "Transition", doc: "Plays one of its poses, chosen by an int parameter, cross-fading." },
  { variant: "OneShot", doc: "Plays a pose once over another when a trigger fires." },
  { variant: "TimeScale", doc: "Plays its pose faster or slower by a float parameter." },
  { variant: "TimeSeek", doc: "Jumps its pose to a time set by a float parameter." },
];

/** The fields a card's pins set (the Details panel leaves them to the wires). */
export const PIN_FIELDS = ["a", "b", "base", "shot", "input", "inputs", "states", "start", "transitions"];

/** The engine's rule for node and parameter names. */
export const isName = (name: string) => /^[A-Za-z0-9_-]+$/.test(name);

const VARIANTS = Object.keys(LABELS) as Variant[];

/** A node's kind and fields. */
export function variantOf(node: AnimNode): [Variant, Record<string, unknown>] {
  const [variant, fields] = Object.entries(node)[0] ?? ["Clip", {}];
  return [
    VARIANTS.includes(variant as Variant) ? (variant as Variant) : "Clip",
    (fields ?? {}) as Record<string, unknown>,
  ];
}

const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const text = (v: unknown): string => (typeof v === "string" ? v : "");

/** A node's input pins, in order (`inputs/<i>`; a list ends with one free pin to add an input). */
export function pins(node: AnimNode): string[] {
  const [variant, f] = variantOf(node);
  switch (variant) {
    case "Blend2":
      return ["a", "b"];
    case "OneShot":
      return ["base", "shot"];
    case "TimeScale":
    case "TimeSeek":
      return ["input"];
    case "BlendN":
    case "Transition": {
      const n = list(f["inputs"]).length;
      return Array.from({ length: n + 1 }, (_, i) => `inputs/${i}`);
    }
    default:
      return [];
  }
}

/** The node plugged into `pin` (undefined when free). */
export function childAt(node: AnimNode, pin: string): string | undefined {
  const [variant, f] = variantOf(node);
  const slot = /^inputs\/(\d+)$/.exec(pin);
  if (slot !== null) {
    const item = list(f["inputs"])[Number(slot[1])];
    const name = variant === "Transition" ? text((item as { node?: unknown } | undefined)?.node) : text(item);
    return name === "" ? undefined : name;
  }
  const name = text(f[pin]);
  return name === "" ? undefined : name;
}

/** The nodes a node plays (a state machine's: its states' nodes). */
export function children(node: AnimNode): string[] {
  const [variant, f] = variantOf(node);
  if (variant === "StateMachine")
    return Object.values((f["states"] ?? {}) as Record<string, unknown>)
      .map(text)
      .filter((n) => n !== "");
  return pins(node).flatMap((p) => childAt(node, p) ?? []);
}

/** Whether `from` plays `to`, directly or through other nodes. */
export function plays(graph: AnimGraph, from: string, to: string): boolean {
  const seen = new Set<string>();
  const stack = [from];
  while (stack.length > 0) {
    const n = stack.pop() as string;
    if (n === to) return true;
    if (seen.has(n)) continue;
    seen.add(n);
    const node = graph.nodes[n];
    if (node !== undefined) stack.push(...children(node));
  }
  return false;
}

/** Where `name` is played: its parent and pin (a state machine's: `states/<state>`). */
export function parentOf(graph: AnimGraph, name: string): { node: string; pin: string } | undefined {
  for (const [parent, node] of Object.entries(graph.nodes)) {
    const [variant, f] = variantOf(node);
    if (variant === "StateMachine") {
      const state = Object.entries((f["states"] ?? {}) as Record<string, unknown>).find(([, n]) => n === name);
      if (state !== undefined) return { node: parent, pin: `states/${state[0]}` };
      continue;
    }
    const pin = pins(node).find((p) => childAt(node, p) === name);
    if (pin !== undefined) return { node: parent, pin };
  }
  return undefined;
}

/** Nodes the Output Pose reaches. */
export function reached(graph: AnimGraph): Set<string> {
  const seen = new Set<string>();
  const walk = (name: string) => {
    const node = graph.nodes[name];
    if (seen.has(name) || node === undefined) return;
    seen.add(name);
    children(node).forEach(walk);
  };
  walk(graph.root);
  return seen;
}

export type Plan = { edits: AnimGraphEdit[] } | { refused: string };

/**
 * The edits that play `child` from `target`'s `pin` (the Output Pose's: make it the root). A child
 * played elsewhere moves (unplugged there first); a loop is refused.
 */
export function connectEdits(graph: AnimGraph, child: string, target: string, pin: string): Plan {
  if (!(child in graph.nodes)) return { refused: `${child} isn't a node` };
  if (target === OUTPUT) {
    if (graph.root === child) return { edits: [] };
    return { edits: [...unplugFrom(graph, child), { SetRoot: { name: child } }] };
  }
  const node = graph.nodes[target];
  if (node === undefined || !pins(node).includes(pin)) return { refused: `${target} has no input ${pin}` };
  if (child === target || plays(graph, child, target))
    return { refused: `That wire would make a loop: ${child} already plays ${target}.` };
  if (childAt(node, pin) === child) return { edits: [] };
  const from = parentOf(graph, child);
  if (from?.node === target && from.pin.startsWith("inputs/") && pin.startsWith("inputs/"))
    return { refused: `${child} is already an input of ${target}: unplug it first.` };
  if (from !== undefined && from.pin.startsWith("states/"))
    return { refused: `${child} is a state of ${from.node}: it can't also be an input.` };
  return { edits: [...unplugFrom(graph, child), { Connect: { node: target, pin, child } }] };
}

/** Unplugs `child` from where it is played now, if anywhere (the root stays: something must play). */
function unplugFrom(graph: AnimGraph, child: string): AnimGraphEdit[] {
  const from = parentOf(graph, child);
  if (from === undefined || from.pin.startsWith("states/")) return [];
  return [{ Connect: { node: from.node, pin: from.pin, child: null } }];
}

/** The edit that unplugs `target`'s `pin` (none for the Output Pose: the root is replaced, not cleared). */
export function unplugEdits(graph: AnimGraph, target: string, pin: string): AnimGraphEdit[] {
  if (target === OUTPUT) return [];
  const node = graph.nodes[target];
  if (node === undefined || childAt(node, pin) === undefined) return [];
  return [{ Connect: { node: target, pin, child: null } }];
}

/** A name not yet used, from `base` (`blend`, `blend_2`, …). */
export function freshName(graph: AnimGraph, base: string): string {
  const stem =
    base
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, "_")
      .replace(/^_+|_+$/g, "") || "node";
  const taken = (n: string) => n in graph.nodes || n in graph.parameters;
  if (!taken(stem)) return stem;
  for (let i = 2; ; i++) if (!taken(`${stem}_${i}`)) return `${stem}_${i}`;
}

/** A new node of `variant` with its pins free (`clip` for a Sequence Player). */
export function freshNode(variant: Variant, clip?: string): AnimNode | undefined {
  switch (variant) {
    case "Clip":
      return clip === undefined ? undefined : { Clip: { clip, looping: true } };
    case "Blend2":
      return { Blend2: { a: "", b: "", amount: "" } };
    case "BlendN":
      return { BlendN: { inputs: [], weights: [] } };
    case "OneShot":
      return { OneShot: { base: "", shot: "", request: "" } };
    case "TimeScale":
      return { TimeScale: { input: "", scale: "" } };
    case "TimeSeek":
      return { TimeSeek: { input: "", seek_request: "" } };
    case "Transition":
      return { Transition: { inputs: [], select: "" } };
    case "StateMachine":
      return { StateMachine: { states: {}, start: "" } };
  }
}

/** The clip's name (`asset:…#clip/walk` → `walk`), for a Sequence Player's node name and card. */
export const clipLabel = (clip: string): string =>
  clip
    .split("/")
    .pop()
    ?.replace(/\.clip\.ron$/, "") ?? clip;

/** The edits that add a node (and, for the first one, make it the root). */
export function addEdits(
  graph: AnimGraph,
  node: AnimNode,
  name: string,
  at: { x: number; y: number },
): AnimGraphEdit[] {
  const edits: AnimGraphEdit[] = [{ AddNode: { name, node, at: pair(at.x, at.y) } }];
  if (!(graph.root in graph.nodes)) edits.push({ SetRoot: { name } });
  return edits;
}

/** How the graph compiles: red when it doesn't validate, amber when nodes are left unplayed. */
export type Compile = { status: "ok" | "warn" | "error"; problems: string[] };

export function compile(graph: AnimGraph, diagnostics: readonly AnimGraphDiagnostic[]): Compile {
  if (diagnostics.length > 0) return { status: "error", problems: diagnostics.map((d) => d.message) };
  const used = reached(graph);
  const loose = Object.keys(graph.nodes).filter((n) => !used.has(n));
  if (loose.length > 0)
    return { status: "warn", problems: loose.map((n) => `${n} isn't connected to the Output Pose: it never plays.`) };
  return { status: "ok", problems: [] };
}

export interface CardData extends Record<string, unknown> {
  name: string;
  variant: Variant | "Output";
  node?: AnimNode;
  /** The card's input pins (`inputs/<i>`, `a`, …). */
  pins: string[];
  /** Not played from the Output Pose: drawn faded. */
  loose: boolean;
  /** A diagnostic names this node. */
  problems: string[];
}

const CARD_W = 220;
const CARD_H = 90;
const PIN_H = 22;

/** A card's height for layout: its title and one row per pin. */
const heightOf = (pinCount: number) => CARD_H + pinCount * PIN_H;

/** Positions for every node: saved ones from `graph.layout`, the rest from dagre (right to left). */
export function layout(graph: AnimGraph): Record<string, { x: number; y: number }> {
  const g = new dagre.graphlib.Graph();
  g.setGraph({ rankdir: "RL", nodesep: 40, ranksep: 90 });
  g.setDefaultEdgeLabel(() => ({}));
  g.setNode(OUTPUT, { width: 160, height: CARD_H });
  for (const [name, node] of Object.entries(graph.nodes))
    g.setNode(name, { width: CARD_W, height: heightOf(pins(node).length) });
  if (graph.root in graph.nodes) g.setEdge(OUTPUT, graph.root);
  for (const [name, node] of Object.entries(graph.nodes))
    if (variantOf(node)[0] !== "StateMachine") for (const child of children(node)) g.setEdge(name, child);
  dagre.layout(g);
  const out: Record<string, { x: number; y: number }> = {};
  for (const name of [OUTPUT, ...Object.keys(graph.nodes)]) {
    const saved = graph.layout[name];
    if (saved !== undefined) {
      out[name] = { x: saved[0], y: saved[1] };
      continue;
    }
    const n = g.node(name);
    out[name] = { x: n.x - n.width / 2, y: n.y - n.height / 2 };
  }
  // The Output Pose sits right of the root wherever the root was placed.
  const root = out[graph.root];
  if (root !== undefined && graph.layout[graph.root] !== undefined)
    out[OUTPUT] = { x: root.x + CARD_W + 90, y: root.y };
  return out;
}

/** The edit that keeps a dragged card where it was dropped. */
export const moveEdit = (node: string, at: { x: number; y: number }): AnimGraphEdit => ({
  SetPosition: { node, at: pair(at.x, at.y) },
});

/** dagre's positions for every node, ignoring saved ones (Tidy), as one SetPosition each. */
export function tidyEdits(graph: AnimGraph): AnimGraphEdit[] {
  const fresh = layout({ ...graph, layout: {} });
  return Object.keys(graph.nodes).map((node) => {
    const at = fresh[node] ?? { x: 0, y: 0 };
    return { SetPosition: { node, at: pair(at.x, at.y) } };
  });
}

/** The cards and wires of the AnimGraph (state machines show as one card; their states are 20.13's). */
export function toGraph(
  graph: AnimGraph,
  diagnostics: readonly AnimGraphDiagnostic[],
  at: Readonly<Record<string, { x: number; y: number }>> = {},
): { nodes: Node<CardData>[]; edges: Edge[] } {
  const auto = layout(graph);
  const used = reached(graph);
  const problems = (name: string) => diagnostics.filter((d) => d.node === name).map((d) => d.message);
  const nodes: Node<CardData>[] = [
    {
      id: OUTPUT,
      type: "anim",
      position: at[OUTPUT] ?? auto[OUTPUT] ?? { x: 0, y: 0 },
      deletable: false,
      data: { name: "Output Pose", variant: "Output", pins: ["pose"], loose: false, problems: [] },
    },
    ...Object.entries(graph.nodes).map(([name, node]) => ({
      id: name,
      type: "anim",
      position: at[name] ?? auto[name] ?? { x: 0, y: 0 },
      data: {
        name,
        variant: variantOf(node)[0],
        node,
        pins: pins(node),
        loose: !used.has(name),
        problems: problems(name),
      },
    })),
  ];
  const wire = (from: string, to: string, pin: string): Edge => ({
    id: `${from}->${to}:${pin}`,
    source: from,
    sourceHandle: "pose",
    target: to,
    targetHandle: pin,
    type: "wire",
    data: { exec: false, from: "pose", to: "pose" },
  });
  const edges: Edge[] = [];
  if (graph.root in graph.nodes) edges.push(wire(graph.root, OUTPUT, "pose"));
  for (const [name, node] of Object.entries(graph.nodes))
    for (const pin of pins(node)) {
      const child = childAt(node, pin);
      if (child !== undefined && child in graph.nodes) edges.push(wire(child, name, pin));
    }
  return { nodes, edges };
}

/** A parameter's kind, in the Variables list's words. */
export function parameterKind(p: Parameter): "Float" | "Int" | "Bool" | "Trigger" {
  if (p === "Trigger") return "Trigger";
  if ("Float" in p) return "Float";
  if ("Int" in p) return "Int";
  return "Bool";
}

/** A parameter of `kind` at its zero value. */
export function freshParameter(kind: "Float" | "Int" | "Bool" | "Trigger"): Parameter {
  if (kind === "Float") return { Float: 0 };
  if (kind === "Int") return { Int: 0 };
  if (kind === "Bool") return { Bool: false };
  return "Trigger";
}

/** The state machine nodes (My Blueprint's Graphs, after the AnimGraph). */
export const machines = (graph: AnimGraph): string[] =>
  Object.entries(graph.nodes)
    .filter(([, n]) => variantOf(n)[0] === "StateMachine")
    .map(([name]) => name);
