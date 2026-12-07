// The material's layer graph (M18 18.25, ADR-0385): `Material.nodes` as cards and wires, and the
// edits a gesture makes. Edits work on a copy that may be unfinished (a new layer not wired in
// yet); `problem` says what keeps it from saving, with the engine's own rules (ADR-0068).
import type { Edge, Node } from "@xyflow/react";

import { nodeInputs, nodeVariant, type MaterialJson } from "./model";

/** The output card's id: never a node name (the engine allows only letters, digits, `_` and `-`). */
export const OUTPUT = "output:";

/** The engine's rule for node names. */
export const isNodeName = (name: string) => /^[A-Za-z0-9_-]+$/.test(name);

export type Variant = "Slab" | "Vertical" | "Horizontal" | "Coverage";

/** A card's inputs, by variant: the field holding each input's node name. */
export const INPUTS: Record<Variant, readonly string[]> = {
  Slab: [],
  Vertical: ["top", "bottom"],
  Horizontal: ["a", "b"],
  Coverage: ["node"],
};

/** What the palette offers, with each card's title. */
export const PALETTE: readonly { variant: Variant; title: string; doc: string }[] = [
  { variant: "Slab", title: "Layer", doc: "A surface: colour, metal, roughness, textures and lobes." },
  { variant: "Vertical", title: "Stack", doc: "One layer on top of another (a coat over paint)." },
  { variant: "Horizontal", title: "Blend", doc: "Two layers side by side, mixed by an amount or a mask." },
  { variant: "Coverage", title: "Coverage", doc: "A layer made partly see-through." },
];

export const titleOf = (variant: string) => PALETTE.find((p) => p.variant === variant)?.title ?? variant;

export interface CardData extends Record<string, unknown> {
  name: string;
  variant: Variant | "Output";
  value: Record<string, unknown>;
  /** Not reached from the output: drawn faded, and the material can't save. */
  loose: boolean;
  /** The engine refused the last save naming this node. */
  refused: boolean;
}

const asVariant = (v: string | undefined): Variant | undefined =>
  v === "Slab" || v === "Vertical" || v === "Horizontal" || v === "Coverage" ? v : undefined;

/** Nodes reached from the root. */
export function reached(material: MaterialJson): Set<string> {
  const seen = new Set<string>();
  const walk = (name: string) => {
    if (seen.has(name) || !(name in material.nodes)) return;
    seen.add(name);
    nodeInputs(material.nodes[name]).forEach(walk);
  };
  walk(material.root);
  return seen;
}

/** Whether `from` (transitively) reads `name`. */
function reads(material: MaterialJson, from: string, name: string): boolean {
  const seen = new Set<string>();
  const walk = (n: string): boolean => {
    if (n === name) return true;
    if (seen.has(n)) return false;
    seen.add(n);
    return nodeInputs(material.nodes[n]).some(walk);
  };
  return walk(from);
}

/** What keeps the material from saving, or undefined when the engine would take it. */
export function problem(material: MaterialJson): string | undefined {
  if (!(material.root in material.nodes)) return "Connect a layer to the output.";
  for (const [name, node] of Object.entries(material.nodes)) {
    const [variant, value] = nodeVariant(node) ?? [];
    for (const pin of INPUTS[asVariant(variant) ?? "Slab"]) {
      const target = ((value ?? {}) as Record<string, unknown>)[pin];
      if (typeof target !== "string" || !(target in material.nodes))
        return `${titleOf(variant ?? "")} "${name}" needs its ${pin} input connected.`;
    }
  }
  // Name the top of a loose branch: the card that wiring to the output would fix.
  const used = reached(material);
  const loose = Object.keys(material.nodes).filter((n) => !used.has(n));
  const read = new Set(loose.flatMap((n) => nodeInputs(material.nodes[n])));
  const top = loose.find((n) => !read.has(n)) ?? loose[0];
  if (top !== undefined) return `"${top}" isn't connected to the output.`;
  return undefined;
}

/** The cards and wires, laid out from the output leftwards (`at` keeps cards the user moved). */
export function toGraph(
  material: MaterialJson,
  at: Readonly<Record<string, { x: number; y: number }>>,
  refused?: string,
): { nodes: Node<CardData>[]; edges: Edge[] } {
  const used = reached(material);
  const auto = autoLayout(material);
  const card = (name: string, variant: CardData["variant"], value: Record<string, unknown>): Node<CardData> => ({
    id: name,
    type: "card",
    position: at[name] ?? auto[name] ?? { x: 0, y: 0 },
    data: { name, variant, value, loose: name !== OUTPUT && !used.has(name), refused: refused === name },
  });
  const nodes = [
    card(OUTPUT, "Output", { root: material.root }),
    ...Object.entries(material.nodes).map(([name, node]) => {
      const [variant, value] = nodeVariant(node) ?? ["Slab", {}];
      return card(name, asVariant(variant) ?? "Slab", (value ?? {}) as Record<string, unknown>);
    }),
  ];
  const wire = (from: string, to: string, pin: string): Edge => ({
    id: `${from}->${to}:${pin}`,
    source: from,
    sourceHandle: "out",
    target: to,
    targetHandle: pin,
    type: "wire",
    data: { exec: false, from: "layer", to: "layer" },
  });
  const edges: Edge[] = [];
  if (material.root in material.nodes) edges.push(wire(material.root, OUTPUT, "surface"));
  for (const [name, node] of Object.entries(material.nodes)) {
    const [variant, value] = nodeVariant(node) ?? [];
    for (const pin of INPUTS[asVariant(variant) ?? "Slab"]) {
      const from = ((value ?? {}) as Record<string, unknown>)[pin];
      if (typeof from === "string" && from in material.nodes) edges.push(wire(from, name, pin));
    }
  }
  return { nodes, edges };
}

const COLUMN = 300;
const ROW = 190;

/** Columns by distance from the output (deepest use wins), rows in the order reached; loose cards last. */
export function autoLayout(material: MaterialJson): Record<string, { x: number; y: number }> {
  const depth: Record<string, number> = {};
  const order: string[] = [];
  const visit = (name: string, d: number, path: Set<string>) => {
    if (!(name in material.nodes) || path.has(name)) return;
    if (!order.includes(name)) order.push(name);
    depth[name] = Math.max(depth[name] ?? 0, d);
    const next = new Set(path).add(name);
    nodeInputs(material.nodes[name]).forEach((n) => visit(n, d + 1, next));
  };
  visit(material.root, 1, new Set());
  const loose = Object.keys(material.nodes)
    .filter((n) => !order.includes(n))
    .sort();
  const deepest = Math.max(1, ...Object.values(depth));
  loose.forEach((n) => {
    order.push(n);
    depth[n] = deepest + 1;
  });
  const rows: Record<number, number> = {};
  const out: Record<string, { x: number; y: number }> = { [OUTPUT]: { x: 0, y: 0 } };
  for (const name of order) {
    const d = depth[name] ?? 1;
    const row = rows[d] ?? 0;
    rows[d] = row + 1;
    out[name] = { x: -d * COLUMN, y: row * ROW };
  }
  return out;
}

/** Where a new card goes: a column left of the connected cards, below any card already there. */
export function freeSpot(cards: readonly Node<CardData>[]): { x: number; y: number } {
  const wired = cards.filter((c) => !c.data.loose);
  const x = Math.min(0, ...wired.map((c) => c.position.x)) - COLUMN;
  const column = cards.filter((c) => Math.abs(c.position.x - x) < COLUMN / 2);
  const top = Math.min(0, ...wired.map((c) => c.position.y));
  return { x, y: column.length === 0 ? top : Math.max(...column.map((c) => c.position.y)) + ROW };
}

/** A fresh node of `variant`; a layer starts from the engine's defaults for the fields shown first. */
export function freshNode(variant: Variant): Record<string, unknown> {
  if (variant === "Slab")
    return {
      Slab: {
        base_color: [0.8, 0.8, 0.8, 1],
        metallic: 0,
        roughness: 0.5,
        specular: 0.5,
        emissive: [0, 0, 0],
        emissive_strength: 1,
        normal_scale: 1,
        occlusion_strength: 1,
        transmittance: [0, 0, 0],
      },
    };
  if (variant === "Vertical") return { Vertical: { top: "", bottom: "" } };
  if (variant === "Horizontal") return { Horizontal: { a: "", b: "", mix: 0.5, mix_texture: null } };
  return { Coverage: { node: "", coverage: 1 } };
}

/** A name not yet used: `layer`, `layer_2`, … */
export function freshName(material: MaterialJson, variant: Variant): string {
  const base = titleOf(variant).toLowerCase();
  if (!(base in material.nodes)) return base;
  for (let i = 2; ; i++) if (!(`${base}_${i}` in material.nodes)) return `${base}_${i}`;
}

/** Adds a node; it stays loose (unsaved) until wired in. */
export function addNode(material: MaterialJson, variant: Variant): [MaterialJson, string] {
  const name = freshName(material, variant);
  return [{ ...material, nodes: { ...material.nodes, [name]: freshNode(variant) } }, name];
}

/** Wires `from`'s output into `to`'s `pin` (the output card's pin sets the root); a loop is refused. */
export function connect(material: MaterialJson, from: string, to: string, pin: string): MaterialJson | undefined {
  if (!(from in material.nodes) || from === to) return undefined;
  if (to === OUTPUT) return { ...material, root: from };
  const [variant, value] = nodeVariant(material.nodes[to]) ?? [];
  const kind = asVariant(variant);
  if (kind === undefined || !INPUTS[kind].includes(pin) || reads(material, from, to)) return undefined;
  return {
    ...material,
    nodes: { ...material.nodes, [to]: { [kind]: { ...(value as Record<string, unknown>), [pin]: from } } },
  };
}

/** Unplugs `to`'s `pin` (leaving it to connect again). */
export function disconnect(material: MaterialJson, to: string, pin: string): MaterialJson {
  if (to === OUTPUT) return { ...material, root: "" };
  const [variant, value] = nodeVariant(material.nodes[to]) ?? [];
  const kind = asVariant(variant);
  if (kind === undefined) return material;
  return { ...material, nodes: { ...material.nodes, [to]: { [kind]: { ...(value as object), [pin]: "" } } } };
}

/** Removes node `name` and unplugs every input that read it. */
export function removeNode(material: MaterialJson, name: string): MaterialJson {
  if (!(name in material.nodes)) return material;
  let next: MaterialJson = {
    ...material,
    nodes: Object.fromEntries(Object.entries(material.nodes).filter(([n]) => n !== name)),
  };
  if (next.root === name) next = { ...next, root: "" };
  for (const [other, node] of Object.entries(next.nodes)) {
    const [variant, value] = nodeVariant(node) ?? [];
    const kind = asVariant(variant);
    if (kind === undefined) continue;
    for (const pin of INPUTS[kind])
      if ((value as Record<string, unknown>)[pin] === name) next = disconnect(next, other, pin);
  }
  return next;
}

/** Renames node `from` to `to` everywhere; undefined when `to` is taken or not a valid name. */
export function renameNode(material: MaterialJson, from: string, to: string): MaterialJson | undefined {
  const name = to.trim();
  if (!(from in material.nodes) || !isNodeName(name) || name in material.nodes) return undefined;
  const swap = (n: unknown) => (n === from ? name : n);
  const nodes = Object.fromEntries(
    Object.entries(material.nodes).map(([n, node]) => {
      const [variant, value] = nodeVariant(node) ?? [];
      const kind = asVariant(variant);
      const fields = { ...(value as Record<string, unknown>) };
      if (kind !== undefined) for (const pin of INPUTS[kind]) fields[pin] = swap(fields[pin]);
      return [n === from ? name : n, kind === undefined ? node : { [kind]: fields }];
    }),
  );
  return { ...material, nodes, root: material.root === from ? name : material.root };
}
