// A utility option's factors (M23b 23b.3): the `utility.` curve nodes linked to its `factorN` pins,
// and the `graph.apply` edits that change them.
import type { GraphEdit, Input } from "../graph/model";
import type { BrainGraph } from "./brain";
import { freshId } from "./edit";
import type { Curve, Points } from "./ScoreCurve";

export interface Factor {
  /** The option's pin: `factor0`. */
  pin: string;
  /** The curve node, and what is linked from it. */
  node: string;
  op: string;
  inputs: Record<string, Input>;
}

/** Where a factor's number comes from: something remembered, a scoring graph, or always the same. */
export const SOURCES = { key: "what it remembers", graph: "a scoring graph", value: "a number" } as const;
export type Source = keyof typeof SOURCES;

const factorNumber = (pin: string) => Number(/^factor(\d+)$/.exec(pin)?.[1] ?? NaN);

/** The option's factors in order, those linked to a curve. */
export function factorsOf(graph: BrainGraph, option: string): Factor[] {
  return Object.entries(graph.nodes[option]?.inputs ?? {})
    .flatMap(([pin, input]) => {
      const node = "Link" in input ? input.Link[0] : "";
      const { op, inputs } = graph.nodes[node] ?? { op: "", inputs: {} };
      return !Number.isNaN(factorNumber(pin)) && op.startsWith("utility.") ? [{ pin, node, op, inputs }] : [];
    })
    .sort((a, b) => factorNumber(a.pin) - factorNumber(b.pin));
}

export const sourceOf = (f: Factor): Source | undefined =>
  (Object.keys(SOURCES) as Source[]).find((s) => f.inputs[s] !== undefined);

/** A curve node's constants, as `ai.curve_sample` takes them. */
export function constants(f: Factor): Record<string, unknown> {
  const held = Object.entries(f.inputs).flatMap(([pin, i]) => ("Value" in i ? [[pin, i.Value] as const] : []));
  return Object.fromEntries(held);
}

const opOf = (curve: Curve) => `utility.${(Object.keys(curve)[0] ?? "").toLowerCase()}`;

/** The pins a curve's settings go on; points are written `0 0, 0.5 1`. */
function pinsOf(node: string, curve: Curve): GraphEdit[] {
  return Object.entries(Object.values(curve)[0] ?? {}).map(([pin, value]) => ({
    SetValue: {
      node,
      pin,
      value: Array.isArray(value)
        ? { Text: (value as Points).map(([x, y]) => `${x} ${y}`).join(", ") }
        : { Float: value },
    },
  }));
}

/** Gives a factor another curve; another shape is another node, fed by the same thing. */
export function setCurve(graph: BrainGraph, option: string, f: Factor, curve: Curve): GraphEdit[] {
  const op = opOf(curve);
  if (op === f.op) return pinsOf(f.node, curve);
  const id = freshId();
  const source = sourceOf(f);
  const from = source === undefined ? undefined : f.inputs[source];
  const fed: GraphEdit[] =
    source === undefined || from === undefined
      ? []
      : "Value" in from
        ? [{ SetValue: { node: id, pin: source, value: from.Value } }]
        : [{ Connect: { from: from.Link[0], from_pin: from.Link[1], to: id, to_pin: source } }];
  return [
    { RemoveNode: { id: f.node } },
    { AddNode: { id, op, at: null } },
    ...pinsOf(id, curve),
    ...fed,
    { Connect: { from: id, from_pin: "out", to: option, to_pin: f.pin } },
  ];
}

/** One more factor: a straight line on what `key` holds. */
export function addFactor(graph: BrainGraph, option: string, key: string | undefined): GraphEdit[] {
  const id = freshId();
  const next = Math.max(-1, ...factorsOf(graph, option).map((f) => factorNumber(f.pin))) + 1;
  const source: GraphEdit =
    key === undefined
      ? { SetValue: { node: id, pin: "value", value: { Float: 1 } } }
      : { SetValue: { node: id, pin: "key", value: { Text: key } } };
  return [
    { AddNode: { id, op: "utility.linear", at: null } },
    source,
    { Connect: { from: id, from_pin: "out", to: option, to_pin: `factor${next}` } },
  ];
}

export const removeFactor = (f: Factor): GraphEdit[] => [{ RemoveNode: { id: f.node } }];

/** Feeds a factor from another kind of thing. */
export function setSource(f: Factor, source: Source, first: string): GraphEdit[] {
  const was = sourceOf(f);
  const value = source === "value" ? { Float: 1 } : { Text: first };
  return [
    ...(was === undefined ? [] : [{ Disconnect: { to: f.node, to_pin: was } } as GraphEdit]),
    { SetValue: { node: f.node, pin: source, value } },
  ];
}
