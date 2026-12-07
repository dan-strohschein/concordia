// Reading a material for its editors (ADR-0385): the material, and the widgets the engine's schemas
// give its surface, a layer and the operators.
import type { EditorSession } from "../engine/session";
import { widgetFor, type Widget } from "../inspector/widgets";
import type { MaterialJson } from "./model";

export interface Loaded {
  material: MaterialJson;
  migrated: boolean;
  /** The `Material` struct (its surface fields). */
  materialWidget: Widget;
  /** A layer (`Slab`). */
  layerWidget: Widget;
  /** A node (`MaterialNode`): its variants' fields, for the operators. */
  nodeWidget: Widget;
}

export async function loadMaterial(session: EditorSession, path: string): Promise<Loaded> {
  const [read, schema] = await Promise.all([
    session.call<{ material: MaterialJson; migrated: boolean }>("material.get", { path }),
    session.schema("Material") as Promise<Record<string, unknown>>,
  ]);
  const defs = (schema["$defs"] as Record<string, unknown> | undefined) ?? {};
  return {
    material: read.material,
    migrated: read.migrated,
    materialWidget: widgetFor(schema, defs),
    layerWidget: widgetFor(defs["Slab"], defs),
    nodeWidget: widgetFor(defs["MaterialNode"], defs),
  };
}

/** The engine's reason, without the JSON-RPC wrapping. */
export const reason = (e: unknown): string => (e instanceof Error ? e.message : String(e));
