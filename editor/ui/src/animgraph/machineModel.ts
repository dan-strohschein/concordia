// A State Machine's graph (M20 20.13, ADR-0422): its states as rounded boxes, the Entry node naming
// the start, and transitions as arrows; plus the `AnimGraphEdit`s each gesture makes. A state plays
// one node of the AnimGraph: opening it shows that node's pose graph (`Scope`).
import dagre from "@dagrejs/dagre";
import type { Edge, Node } from "@xyflow/react";

import type { StateTransition } from "../api/generated/StateTransition";
import {
  type AnimGraph,
  type AnimGraphDiagnostic,
  type AnimGraphEdit,
  children,
  type Plan,
  type PoseView,
  variantOf,
  wholeGraph,
} from "./graphModel";

export type { StateTransition };

/** What the centre shows: the AnimGraph, a state machine's states, or one state's pose graph. */
export type Scope =
  { kind: "graph" } | { kind: "machine"; machine: string } | { kind: "state"; machine: string; state: string };

export const TOP: Scope = { kind: "graph" };

/** The Entry node's id in a machine's graph. */
export const ENTRY = "entry:";

/** A machine's states, start and transitions (empty when `name` isn't a state machine). */
export interface Machine {
  states: Record<string, string>;
  start: string;
  transitions: StateTransition[];
}

export function machineOf(graph: AnimGraph, name: string): Machine | undefined {
  const node = graph.nodes[name];
  if (node === undefined) return undefined;
  const [variant, f] = variantOf(node);
  if (variant !== "StateMachine") return undefined;
  return {
    states: (f["states"] ?? {}) as Record<string, string>,
    start: typeof f["start"] === "string" ? f["start"] : "",
    transitions: (f["transitions"] ?? []) as StateTransition[],
  };
}

/** Whether `scope` still names something in `graph` (a rename or delete may have taken it away). */
export function scopeExists(graph: AnimGraph, scope: Scope): boolean {
  if (scope.kind === "graph") return true;
  const m = machineOf(graph, scope.machine);
  return m !== undefined && (scope.kind === "machine" || scope.state in m.states);
}

/** The nodes `from` plays, itself included. */
export function subtree(graph: AnimGraph, from: string): Set<string> {
  const seen = new Set<string>();
  const walk = (name: string) => {
    const node = graph.nodes[name];
    if (seen.has(name) || node === undefined) return;
    seen.add(name);
    children(node).forEach(walk);
  };
  walk(from);
  return seen;
}

/** Nodes some state plays (directly or below): they show in their state's graph, not the AnimGraph's. */
export function stateOwned(graph: AnimGraph): Set<string> {
  const owned = new Set<string>();
  for (const name of Object.keys(graph.nodes)) {
    const m = machineOf(graph, name);
    if (m === undefined) continue;
    for (const node of Object.values(m.states)) if (node !== "") subtree(graph, node).forEach((n) => owned.add(n));
  }
  return owned;
}

/** Nodes nothing plays (not the root): shown in every pose graph, so they can be wired in. */
export function unplayed(graph: AnimGraph): Set<string> {
  const played = new Set<string>([graph.root]);
  for (const node of Object.values(graph.nodes)) children(node).forEach((c) => played.add(c));
  return new Set(Object.keys(graph.nodes).filter((n) => !played.has(n)));
}

/** The nodes a pose graph shows: a state's subtree, or the AnimGraph's own; free nodes in both. */
export function visible(graph: AnimGraph, scope: Scope): Set<string> {
  const free = unplayed(graph);
  if (scope.kind === "state") {
    const node = machineOf(graph, scope.machine)?.states[scope.state] ?? "";
    return new Set([...(node === "" ? [] : subtree(graph, node)), ...free]);
  }
  const owned = stateOwned(graph);
  return new Set(Object.keys(graph.nodes).filter((n) => !owned.has(n) || free.has(n)));
}

/** The pose graph `scope` shows (a machine's scope has none: it shows states). */
export function poseView(graph: AnimGraph, scope: Scope): PoseView {
  if (scope.kind !== "state") return { ...wholeGraph(graph), nodes: visible(graph, scope) };
  const output = machineOf(graph, scope.machine)?.states[scope.state] ?? "";
  return {
    nodes: visible(graph, scope),
    output,
    slot: { node: scope.machine, pin: `states/${scope.state}` },
    label: "Output Animation Pose",
  };
}

/** The layout key of a state (`<machine>/<state>`, the engine's `state_key`). */
export const stateKey = (machine: string, state: string) => `${machine}/${state}`;

/** A state name not yet used in `machine`, from `base`. */
export function freshState(machine: Machine, base = "State"): string {
  if (!(base in machine.states)) return base;
  for (let i = 2; ; i++) if (!(`${base}_${i}` in machine.states)) return `${base}_${i}`;
}

const pair = (x: number, y: number) => [Math.round(x), Math.round(y)] as unknown as never[];

/** Adds a state (playing `node`, if given) where it was dropped; the first state is the start. */
export function addStateEdits(
  machine: string,
  state: string,
  at: { x: number; y: number },
  node?: string,
): AnimGraphEdit[] {
  return [{ AddState: { machine, state, node: node ?? null, at: pair(at.x, at.y) } }];
}

/** Removes a state with its transitions and the nodes it plays (Unreal deletes a state's graph). */
export function removeStateEdits(graph: AnimGraph, machine: string, state: string): AnimGraphEdit[] {
  const node = machineOf(graph, machine)?.states[state];
  if (node === undefined) return [];
  const nodes = node === "" ? [] : [...subtree(graph, node)];
  return [{ RemoveState: { machine, state } }, ...nodes.map((name) => ({ RemoveNode: { name } }))];
}

/** The edit that keeps a dragged state where it was dropped. */
export const moveStateEdit = (machine: string, state: string, at: { x: number; y: number }): AnimGraphEdit => ({
  SetPosition: { node: machine, state, at: pair(at.x, at.y) },
});

/** The edits a wire drawn in a machine's graph makes: from Entry, a new start; else a transition. */
export function linkEdits(graph: AnimGraph, machine: string, from: string, to: string): Plan {
  const m = machineOf(graph, machine);
  if (m === undefined) return { refused: `${machine} isn't a state machine` };
  if (!(to in m.states)) return { refused: `${to} isn't a state of ${machine}` };
  if (from === ENTRY) return { edits: m.start === to ? [] : [{ SetStart: { machine, state: to } }] };
  if (!(from in m.states)) return { refused: `${from} isn't a state of ${machine}` };
  if (from === to) return { refused: "A transition goes from one state to another." };
  return { edits: [{ AddTransition: { machine, transition: { from, to } } }] };
}

/** Removes transitions by index (highest first, so each index still names the right one). */
export const removeTransitionEdits = (machine: string, indices: readonly number[]): AnimGraphEdit[] =>
  [...new Set(indices)].sort((a, b) => b - a).map((index) => ({ RemoveTransition: { machine, index } }));

/** Replaces transition `index` with `transition`. */
export const setTransitionEdit = (machine: string, index: number, transition: StateTransition): AnimGraphEdit => ({
  SetTransition: { machine, index, transition },
});

export interface StateData extends Record<string, unknown> {
  /** The state machine it belongs to. */
  machine: string;
  /** The state's name ("Entry" for the Entry node). */
  name: string;
  /** The node it plays ("" when none). */
  node: string;
  start: boolean;
  /** Diagnostics naming one of its transitions or its node. */
  problems: string[];
}

export interface TransitionData extends Record<string, unknown> {
  /** The state machine it belongs to. */
  machine: string;
  /** The transition's index (-1: Entry's arrow). */
  index: number;
  /** Its place among the arrows joining the same two states, for spacing. */
  lane: number;
  /** A short summary of its rule. */
  rule: string;
  problem: boolean;
}

const STATE_W = 170;
const STATE_H = 56;

/** Positions for Entry and every state: saved ones win; the rest flow left to right from the start. */
export function machineLayout(graph: AnimGraph, machine: string): Record<string, { x: number; y: number }> {
  const m = machineOf(graph, machine);
  if (m === undefined) return {};
  const g = new dagre.graphlib.Graph({ multigraph: true });
  g.setGraph({ rankdir: "LR", nodesep: 60, ranksep: 110 });
  g.setDefaultEdgeLabel(() => ({}));
  g.setNode(ENTRY, { width: 90, height: 36 });
  for (const s of Object.keys(m.states)) g.setNode(s, { width: STATE_W, height: STATE_H });
  if (m.start in m.states) g.setEdge(ENTRY, m.start);
  m.transitions.forEach((t, i) => {
    if (t.from in m.states && t.to in m.states && t.from !== t.to) g.setEdge(t.from, t.to, {}, String(i));
  });
  dagre.layout(g);
  const out: Record<string, { x: number; y: number }> = {};
  for (const s of [ENTRY, ...Object.keys(m.states)]) {
    const saved = s === ENTRY ? undefined : graph.layout[stateKey(machine, s)];
    if (saved !== undefined) out[s] = { x: saved[0], y: saved[1] };
    else {
      const n = g.node(s);
      out[s] = { x: n.x - n.width / 2, y: n.y - n.height / 2 };
    }
  }
  // Entry sits left of the start wherever the start was placed.
  const start = out[m.start];
  if (start !== undefined && graph.layout[stateKey(machine, m.start)] !== undefined)
    out[ENTRY] = { x: start.x - 150, y: start.y + (STATE_H - 36) / 2 };
  return out;
}

/** Saves where the machine's unplaced states are now, so adding a state doesn't move them. */
export function pinStateEdits(graph: AnimGraph, machine: string): AnimGraphEdit[] {
  const now = machineLayout(graph, machine);
  return Object.keys(machineOf(graph, machine)?.states ?? {})
    .filter((s) => graph.layout[stateKey(machine, s)] === undefined && now[s] !== undefined)
    .map((s) => moveStateEdit(machine, s, now[s] ?? { x: 0, y: 0 }));
}

/** dagre's positions for every state, ignoring saved ones (Tidy), as one SetPosition each. */
export function tidyMachineEdits(graph: AnimGraph, machine: string): AnimGraphEdit[] {
  const fresh = machineLayout({ ...graph, layout: {} }, machine);
  const m = machineOf(graph, machine);
  return Object.keys(m?.states ?? {}).map((s) => moveStateEdit(machine, s, fresh[s] ?? { x: 0, y: 0 }));
}

/** A transition's rule in a few words: its condition, expression and advance mode. */
export function ruleOf(t: StateTransition): string {
  const parts: string[] = [];
  const advance = t.advance ?? "Enabled";
  if (advance === "Disabled") return "disabled";
  if (advance === "Enabled") parts.push("travel only");
  if (t.condition !== undefined && t.condition !== null && t.condition !== "") parts.push(t.condition);
  if (t.expression !== undefined && t.expression !== null && t.expression !== "") parts.push(t.expression);
  if (advance === "Auto" && parts.length === 0) parts.push("always");
  if (t.switch === "AtEnd") parts.push("at end");
  return parts.join(" · ");
}

/** The Entry node, the states and the arrows of `machine`. */
export function toMachineGraph(
  graph: AnimGraph,
  machine: string,
  diagnostics: readonly AnimGraphDiagnostic[],
  at: Readonly<Record<string, { x: number; y: number }>> = {},
): { nodes: Node<StateData>[]; edges: Edge<TransitionData>[] } {
  const m = machineOf(graph, machine);
  if (m === undefined) return { nodes: [], edges: [] };
  const auto = machineLayout(graph, machine);
  const mine = diagnostics.filter((d) => d.node === machine);
  const problemsOf = (state: string) =>
    mine
      .filter((d) => {
        const t = d.transition ?? undefined;
        return t !== undefined ? m.transitions[t]?.from === state : d.message.includes(`state "${state}"`);
      })
      .map((d) => d.message);
  const nodes: Node<StateData>[] = [
    {
      id: ENTRY,
      type: "entry",
      position: at[ENTRY] ?? auto[ENTRY] ?? { x: 0, y: 0 },
      deletable: false,
      data: { machine, name: "Entry", node: "", start: false, problems: [] },
    },
    ...Object.entries(m.states).map(([state, node]) => ({
      id: state,
      type: "state",
      position: at[state] ?? auto[state] ?? { x: 0, y: 0 },
      data: { machine, name: state, node, start: state === m.start, problems: problemsOf(state) },
    })),
  ];
  const lanes = new Map<string, number>();
  const edges: Edge<TransitionData>[] = [];
  if (m.start in m.states)
    edges.push({
      id: `${ENTRY}->${m.start}`,
      source: ENTRY,
      target: m.start,
      type: "transition",
      deletable: false,
      data: { machine, index: -1, lane: 0, rule: "", problem: false },
    });
  m.transitions.forEach((t, index) => {
    const pairKey = `${t.from}->${t.to}`;
    const lane = lanes.get(pairKey) ?? 0;
    lanes.set(pairKey, lane + 1);
    edges.push({
      id: `t${index}`,
      source: t.from,
      target: t.to,
      type: "transition",
      data: { machine, index, lane, rule: ruleOf(t), problem: mine.some((d) => d.transition === index) },
    });
  });
  return { nodes, edges };
}
