// The fracture panel's vocabulary: recipe paths, the patterns it offers and the engine-drawn
// destruction layers it toggles.

/** The patterns the panel cuts with, by name. */
export const PATTERNS = ["Uniform", "Slices"] as const;
export type PatternKind = (typeof PATTERNS)[number];

/** The destruction layers, in the panel's order, with their toggles' names. */
export const LAYERS = [
  { id: "fracture_pieces", label: "Pieces" },
  { id: "fracture_bonds", label: "Bonds" },
  { id: "fracture_clusters", label: "Clusters" },
  { id: "destruction_strain", label: "Strain" },
  { id: "fields", label: "Fields" },
] as const;
export type LayerId = (typeof LAYERS)[number]["id"];

/** Where an entity's recipe goes: `breakables/<its name as a slug, else its id>.breakable.ron`. */
export function recipePath(name: string | undefined, id: string): string {
  const slug = (name ?? "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return `breakables/${slug === "" ? id : slug}.breakable.ron`;
}

/** `fracture.generate`'s pattern for `kind` with `count` cells or slices (slices across x). */
export function patternFor(kind: PatternKind, count: number): Record<string, unknown> {
  return kind === "Uniform" ? { Uniform: { cells: count } } : { Slices: { normal: [1, 0, 0], count } };
}

/** The layers that are on, in the panel's order. */
export function layersOn(on: ReadonlySet<LayerId>): LayerId[] {
  return LAYERS.map((l) => l.id).filter((id) => on.has(id));
}
