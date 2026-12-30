// A position query as a form (M23b 23b.3): its parts in plain words, and what a new part starts as.
// What a part means, and whether its numbers make sense, is the engine's to say.
import type { Curve } from "./ScoreCurve";
import { type Kind, list, number, whole } from "./values";

/** Whom something is about: `"Me"` or `{ Key: "threat" }`. */
export type Subject = "Me" | { Key: string };
type Fields = Record<string, unknown>;
/** One of several kinds: `"Reachable"` or `{ SeenBy: { … } }`. */
export type Variant = string | Record<string, unknown>;

export interface PositionQuery {
  generator: Variant;
  filters: Variant[];
  scores: { measure: Variant; range: [number, number]; curve: Curve }[];
  on_navmesh: boolean;
}
export interface JudgedPoint {
  index: number;
  position: [number, number, number];
  score: number;
  dropped: string | null;
}
export interface Tried {
  best: JudgedPoint | null;
  made: number;
  dropped: number;
  points: JudgedPoint[];
}

export const nameOf = (v: Variant): string => (typeof v === "string" ? v : (Object.keys(v)[0] ?? ""));
export const holds = (v: Variant): unknown => (typeof v === "string" ? undefined : Object.values(v)[0]);
export const fieldsOf = (v: Variant): Fields => {
  const held = holds(v);
  return typeof held === "object" && held !== null && !("Key" in held) ? (held as Fields) : {};
};

export interface Part {
  words: string;
  start: Variant;
}
const ring = { Ring: { around: "Me", radii: [4, 8], count: 8 } };
export const GENERATORS: Record<string, Part> = {
  Ring: { words: "circles", start: ring },
  Grid: { words: "a square", start: { Grid: { around: "Me", half_extent: 8, spacing: 2 } } },
  NavPoints: { words: "walkable ground", start: { NavPoints: { around: "Me", radius: 10, spacing: 2 } } },
  HiddenFrom: {
    words: "walkable ground out of sight",
    start: { HiddenFrom: { around: "Me", radius: 12, spacing: 2, from: "Me", eye_height: 1.6 } },
  },
};
export const MEASURES: Record<string, Part> = {
  Distance: { words: "distance to", start: { Distance: "Me" } },
  Angle: { words: "how far behind", start: { Angle: "Me" } },
  NearestMate: { words: "distance to the nearest mate", start: "NearestMate" },
  PathLength: { words: "how far to walk", start: "PathLength" },
  Sight: { words: "seen by", start: { Sight: { from: "Me", eye_height: 1.6 } } },
};
export const FILTERS: Record<string, Part> = {
  Within: { words: "within limits", start: { Within: { measure: "PathLength", min: null, max: 20 } } },
  SeenBy: { words: "seen by", start: { SeenBy: { from: "Me", eye_height: 1.6 } } },
  HiddenFrom: { words: "hidden from", start: { HiddenFrom: { from: "Me", eye_height: 1.6 } } },
  Reachable: { words: "it can walk to", start: "Reachable" },
};
export const NEW_SCORE = { measure: "PathLength", range: [20, 0], curve: { Linear: { slope: 1, intercept: 0 } } };

/** The plain settings a part may have. */
export const FIELDS: Record<string, { label: string; kind: Kind; unit?: string }> = {
  radii: { label: "Radii", kind: list, unit: "m" },
  count: { label: "Points each", kind: whole },
  half_extent: { label: "Middle to edge", kind: number, unit: "m" },
  spacing: { label: "Between points", kind: number, unit: "m" },
  radius: { label: "Radius", kind: number, unit: "m" },
  eye_height: { label: "Eye height", kind: number, unit: "m" },
  min: { label: "At least", kind: number },
  max: { label: "At most", kind: number },
};
/** The settings that say whom a part is about. */
export const SUBJECTS: Record<string, string> = { around: "Around", from: "Whose eyes" };

const ORDER = ["measure", ...Object.keys(SUBJECTS), ...Object.keys(FIELDS)];
/** A part's settings in the order they read best. */
export const inOrder = (fields: object): [string, unknown][] =>
  Object.entries(fields).sort(([a], [b]) => ORDER.indexOf(a) - ORDER.indexOf(b));

/** `part` as another kind, about the same subjects where it has them. */
export function become(parts: Record<string, Part>, to: string, was: Variant): Variant {
  const start = parts[to]?.start ?? to;
  if (typeof start === "string") return start;
  const [name, held] = Object.entries(start)[0] ?? [to, undefined];
  const before = holds(was);
  const about = typeof before === "string" || (typeof before === "object" && before !== null && "Key" in before);
  // A measure about one subject holds just that.
  if (typeof held !== "object" || held === null) return about ? { [name]: before } : start;
  const old = fieldsOf(was);
  const kept = Object.keys(held).filter((f) => old[f] !== undefined);
  return { [name]: { ...held, ...Object.fromEntries(kept.map((f) => [f, old[f]])) } };
}

/** The tried points on a square map seen from above, `size` wide: x to the right, z down. */
export function mapOf(points: readonly JudgedPoint[], size: number): (JudgedPoint & { x: number; y: number })[] {
  const xs = points.map((p) => p.position[0]);
  const zs = points.map((p) => p.position[2]);
  const [left, top] = [Math.min(...xs), Math.min(...zs)];
  const wide = Math.max(Math.max(...xs) - left, Math.max(...zs) - top, 1e-3);
  const at = (n: number, from: number) => 8 + ((n - from) / wide) * (size - 16);
  return points.map((p) => ({ ...p, x: at(p.position[0], left), y: at(p.position[2], top) }));
}
