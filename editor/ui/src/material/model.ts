// The material editor's pure rules (ADR-0385): a material's layers, the setting groups a layer's
// fields fall into, and the preview the engine is asked for.
import type { Field } from "../inspector/widgets";

/** A `.material.ron` as `material.get` returns it (ADR-0068). */
export interface MaterialJson {
  nodes: Record<string, unknown>;
  root: string;
  alpha_mode: unknown;
  cull?: string;
  depth_test?: boolean;
  depth_write?: string;
  unlit: boolean;
  [extra: string]: unknown;
}

export const isMaterial = (path: string) => path.endsWith(".material.ron");

/** A node's variant name (`Slab`, `Vertical`, `Horizontal`, `Coverage`) and its value. */
export function nodeVariant(node: unknown): [string, unknown] | undefined {
  if (typeof node !== "object" || node === null || Array.isArray(node)) return undefined;
  const [entry] = Object.entries(node);
  return entry;
}

/** The node names a node refers to (its inputs), in field order. */
export function nodeInputs(node: unknown): string[] {
  const [variant, value] = nodeVariant(node) ?? [];
  const v = (value ?? {}) as Record<string, unknown>;
  const names = (keys: string[]) => keys.map((k) => v[k]).filter((n): n is string => typeof n === "string");
  if (variant === "Vertical") return names(["top", "bottom"]);
  if (variant === "Horizontal") return names(["a", "b"]);
  if (variant === "Coverage") return names(["node"]);
  return [];
}

/** The material's layers (Slab nodes): those reached from the root first (depth-first), then the rest by name. */
export function layerNames(material: MaterialJson): string[] {
  const seen: string[] = [];
  const walk = (name: string) => {
    if (seen.includes(name) || !(name in material.nodes)) return;
    seen.push(name);
    nodeInputs(material.nodes[name]).forEach(walk);
  };
  walk(material.root);
  Object.keys(material.nodes)
    .sort()
    .forEach((name) => {
      if (!seen.includes(name)) seen.push(name);
    });
  return seen.filter((name) => nodeVariant(material.nodes[name])?.[0] === "Slab");
}

/** Layer `name`'s fields, or undefined when it isn't a layer. */
export function layerOf(material: MaterialJson, name: string): Record<string, unknown> | undefined {
  const [variant, value] = nodeVariant(material.nodes[name]) ?? [];
  return variant === "Slab" ? ((value ?? {}) as Record<string, unknown>) : undefined;
}

/** The material with layer `name`'s fields replaced. */
export function withLayer(material: MaterialJson, name: string, slab: Record<string, unknown>): MaterialJson {
  return { ...material, nodes: { ...material.nodes, [name]: { Slab: slab } } };
}

/** The settings panel's sections, each a list of a layer's field names (in the order shown). */
export const LAYER_GROUPS: readonly { title: string; fields: readonly string[]; open: boolean }[] = [
  { title: "Base", fields: ["base_color", "base_color_texture", "metallic", "roughness", "specular"], open: true },
  {
    title: "Detail maps",
    fields: ["metallic_roughness_texture", "normal_texture", "normal_scale", "occlusion_texture", "occlusion_strength"],
    open: false,
  },
  { title: "Emission", fields: ["emissive", "emissive_strength", "emissive_texture"], open: false },
  { title: "Transmission", fields: ["transmittance"], open: false },
  { title: "Extra lobes", fields: ["haze", "fuzz", "subsurface", "thin_film"], open: false },
  {
    title: "UVs and projection",
    fields: ["base_color_uv", "metallic_roughness_uv", "normal_uv", "occlusion_uv", "emissive_uv", "triplanar"],
    open: false,
  },
];

/** The layer's fields grouped for the panel; fields no group names go in a last "Other" group, so none is hidden. */
export function groupFields(fields: readonly Field[]): { title: string; fields: Field[]; open: boolean }[] {
  const byName = new Map(fields.map((f) => [f.name, f]));
  const groups = LAYER_GROUPS.map((g) => ({
    title: g.title,
    open: g.open,
    fields: g.fields.map((n) => byName.get(n)).filter((f): f is Field => f !== undefined),
  })).filter((g) => g.fields.length > 0);
  const named = new Set(LAYER_GROUPS.flatMap((g) => g.fields));
  const other = fields.filter((f) => !named.has(f.name));
  return other.length > 0 ? [...groups, { title: "Other", fields: other, open: false }] : groups;
}

export type PreviewShape = "sphere" | "cube" | "plane";
export type PreviewLighting = "studio" | "outdoor" | "night";
export type PreviewBackground = "sky" | "dark" | "checker";

/** How the preview looks at the material: its shape, light, background and camera. */
export interface PreviewView {
  shape: PreviewShape;
  lighting: PreviewLighting;
  background: PreviewBackground;
  yaw: number;
  pitch: number;
  distance: number;
}

export const DEFAULT_VIEW: PreviewView = {
  shape: "sphere",
  lighting: "studio",
  background: "sky",
  yaw: 20,
  pitch: 15,
  distance: 2.8,
};

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** The view after dragging by (dx, dy) pixels: right turns the shape towards you, up looks from above. */
export function orbit(view: PreviewView, dx: number, dy: number): PreviewView {
  const yaw = ((((view.yaw - dx * 0.5 + 180) % 360) + 360) % 360) - 180;
  return { ...view, yaw, pitch: clamp(view.pitch + dy * 0.4, -85, 85) };
}

/** The view after a wheel step (`deltaY` > 0 moves away). */
export function zoom(view: PreviewView, deltaY: number): PreviewView {
  return { ...view, distance: clamp(view.distance * Math.exp(deltaY * 0.001), 1.2, 8) };
}

/** `material.preview`'s params: the draft, the view, the size, and one quick frame while dragging. */
export function previewParams(
  material: MaterialJson,
  view: PreviewView,
  width: number,
  height: number,
  quick: boolean,
): Record<string, unknown> {
  const side = (n: number) => clamp(Math.round(n), 1, 1024);
  return { material, ...view, width: side(width), height: side(height), ...(quick ? { frames: 1 } : {}) };
}

/** One parameter a Slang material's file declares (M21 21.14a), as the Details panel shows it. */
export interface SlangParameter {
  field: Field;
  /** The parameter's kind (`Float`, `Color`, …): its value's wrapper in `slang.parameters`. */
  kind: string;
  /** The material's override, else the file's default. */
  value: unknown;
}

const record = (v: unknown): Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : {};

/** The widget a parameter kind edits with (its declared range on a `Float`). */
function slangWidget(kind: string, declared: Record<string, unknown>): Field["widget"] {
  const bound = (k: string) => (typeof declared[k] === "number" ? declared[k] : undefined);
  switch (kind) {
    case "Float": {
      const [min, max] = [bound("min"), bound("max")];
      return {
        kind: "number",
        integer: false,
        ...(min === undefined ? {} : { min }),
        ...(max === undefined ? {} : { max }),
      };
    }
    case "Vec3":
      return { kind: "vec3" };
    case "Color":
      return { kind: "color", alpha: true };
    case "Texture":
      return { kind: "asset" };
    default:
      return { kind: "json" };
  }
}

/** A Slang material's file and its reflected parameters (`undefined` for other materials). */
export function slangParameters(material: MaterialJson): { file: string; parameters: SlangParameter[] } | undefined {
  const slang = material["slang"];
  if (typeof slang !== "object" || slang === null) return undefined;
  const s = record(slang);
  const declared = record(record(record(s["module"])["header"])["parameters"]);
  const overrides = record(s["parameters"]);
  const parameters = Object.entries(declared).map(([name, raw]) => {
    const p = record(raw);
    const [kind, fallback] = Object.entries(record(p["default"]))[0] ?? ["Float", 0];
    const override = record(overrides[name])[kind];
    const label = typeof p["label"] === "string" ? p["label"] : name;
    const doc = typeof p["docs"] === "string" ? p["docs"] : "";
    const field: Field = { name, label, doc, widget: slangWidget(kind, p), optional: false };
    return { field, kind, value: override ?? fallback };
  });
  return { file: typeof s["file"] === "string" ? s["file"] : "", parameters };
}

/** `material` with Slang parameter `name` (of `kind`) overridden to `value`. */
export function withSlangParameter(material: MaterialJson, name: string, kind: string, value: unknown): MaterialJson {
  const slang = record(material["slang"]);
  const parameters = { ...record(slang["parameters"]), [name]: { [kind]: value } };
  return { ...material, slang: { ...slang, parameters } };
}
