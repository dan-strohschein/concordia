// The garment paint panel's vocabulary: the maps, modes and falloffs the engine's brush knows
// (`cloth.paint`), and how a map's legend (`cloth.brush`) reads on the page.

/** The debug layer the engine draws the tint and brush ring in. */
export const PAINT_LAYER = "garment_paint";

/** A garment's per-vertex maps, as `cloth.set_map` names them. */
export const MAPS = ["max_distance", "backstop_distance", "backstop_radius", "stiffness", "mass", "damping"] as const;
export type MapName = (typeof MAPS)[number];

/** What a dab does. */
export const MODES = ["Paint", "Erase", "Smooth"] as const;
export type Mode = (typeof MODES)[number];

/** How a dab fades, with the panel's names. */
export const FALLOFFS = [
  { id: "Smooth", label: "smooth" },
  { id: "Linear", label: "linear" },
  { id: "Constant", label: "constant" },
] as const;
export type Falloff = (typeof FALLOFFS)[number]["id"];

/** What a map's tint means (`cloth.brush`'s legend). */
export interface Legend {
  map: string;
  low: number;
  high: number;
  unit: string;
  low_label: string;
  high_label: string;
  low_color: [number, number, number];
  high_color: [number, number, number];
}

const isRgb = (v: unknown): v is [number, number, number] =>
  Array.isArray(v) && v.length === 3 && v.every((c) => typeof c === "number" && Number.isFinite(c));

/** `value` as a legend, or undefined when it doesn't have a legend's shape. */
export function parseLegend(value: unknown): Legend | undefined {
  if (typeof value !== "object" || value === null) return undefined;
  const v = value as Record<string, unknown>;
  const numbers = typeof v["low"] === "number" && typeof v["high"] === "number";
  const strings = ["map", "unit", "low_label", "high_label"].every((k) => typeof v[k] === "string");
  return numbers && strings && isRgb(v["low_color"]) && isRgb(v["high_color"]) ? (v as unknown as Legend) : undefined;
}

const css = ([r, g, b]: [number, number, number]) =>
  `rgb(${[r, g, b].map((c) => Math.round(Math.min(Math.max(c, 0), 1) * 255)).join(" ")})`;

/** The legend's bar: its low colour to its high colour, left to right. */
export function legendGradient(legend: Legend): string {
  return `linear-gradient(to right, ${css(legend.low_color)}, ${css(legend.high_color)})`;
}

/** A value with two decimals and its unit ("0.10 m"). */
export function formatValue(value: number, unit: string): string {
  const text = value.toFixed(2);
  return unit === "" ? text : `${text} ${unit}`;
}

/** A legend end as the bar's caption: "0 m", "0.25 m". */
export function legendEnd(value: number, unit: string): string {
  const text = String(Number(value.toFixed(3)));
  return unit === "" ? text : `${text} ${unit}`;
}
