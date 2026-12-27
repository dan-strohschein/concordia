// File → Import… (M18 18.30): the engines a project imports from, where an import goes, and
// checks on the engine's `import.scan` / `import.run` answers.
import { invoke, isTauri } from "@tauri-apps/api/core";

/** An engine the importer reads, by the engine's import format name. */
export type SourceId = "godot" | "unreal";

export interface Source {
  id: SourceId | "unity";
  title: string;
  /** The file that marks a source folder (what the picker asks for). */
  marker: string;
  doc: string;
  /** Shown greyed out: not imported yet. */
  soon?: boolean;
}

export const SOURCES: readonly Source[] = [
  { id: "godot", title: "Godot", marker: "project.godot", doc: "A Godot 4 project folder." },
  {
    id: "unreal",
    title: "Unreal",
    marker: "bundle.json",
    doc: "A bundle written by the ConcordiaExporter plugin (tools/unreal-exporter).",
  },
  { id: "unity", title: "Unity", marker: "", doc: "Coming in a later release.", soon: true },
];

/** The last part of a path, without a bundle's `.ixbundle`. */
export function folderName(path: string): string {
  const last = path.split(/[\\/]/).filter(Boolean).pop() ?? "";
  return last.replace(/\.ixbundle$/i, "");
}

/** Where an import of `source` goes by default: `imported/<its folder name>`, in engine-safe characters. */
export function defaultDest(source: string): string {
  const name = folderName(source)
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "_")
    .replace(/^_+|_+$/g, "");
  return `imported/${name === "" ? "project" : name}`;
}

/** Why `dest` can't be written into, or undefined: a project-relative folder. */
export function destProblem(dest: string, verb = "import", example = "imported/level1"): string | undefined {
  const d = dest.trim();
  if (d === "") return `Choose a folder in the project to ${verb} into.`;
  if (d.startsWith("/") || /^[A-Za-z]:/.test(d) || d.split(/[\\/]/).includes(".."))
    return `The folder must be inside the project (e.g. ${example}).`;
  return undefined;
}

/** The engine's refusal, in plain words when the folder lacks the source's marker file. */
export function refusal(engine: string, marker: string): string {
  const missing = marker !== "" && engine.includes(marker) && /no such file|not found|cannot (read|find)/i.test(engine);
  return missing ? `This folder has no ${marker}: choose the folder that holds it.` : engine;
}

/** What `import.scan` says the import would write. */
export interface Scan {
  summary: { scenes: number; prefabs: number; materials: number; assets: number; entities: number; files: number };
  report: { summary: { approximated: number; dropped: number; needs_agent: number; blocked: number } };
}

/** What `import.run` wrote. */
export interface Imported {
  files_written: number;
  report: string;
  summary: Scan["summary"];
}

const isCounts = (v: unknown, keys: readonly string[]): boolean =>
  typeof v === "object" && v !== null && keys.every((k) => typeof (v as Record<string, unknown>)[k] === "number");

const SUMMARY = ["scenes", "prefabs", "materials", "assets", "entities", "files"] as const;
const REPORT = ["approximated", "dropped", "needs_agent", "blocked"] as const;

/** Checks an `import.scan` answer. */
export function parseScan(value: unknown): Scan {
  const v = value as Partial<Scan> | null;
  if (!isCounts(v?.summary, SUMMARY) || !isCounts(v?.report?.summary, REPORT))
    throw new Error(`import.scan returned ${JSON.stringify(value)}`);
  return v as Scan;
}

/** Checks an `import.run` answer. */
export function parseImported(value: unknown): Imported {
  const v = value as Partial<Imported> | null;
  if (typeof v?.files_written !== "number" || typeof v.report !== "string" || !isCounts(v.summary, SUMMARY))
    throw new Error(`import.run returned ${JSON.stringify(value)}`);
  return v as Imported;
}

/** "3 scenes, 1 material, 12 assets" (zero counts left out). */
export function describeSummary(s: Scan["summary"]): string {
  const parts = (
    [
      [s.scenes, "scene"],
      [s.prefabs, "prefab"],
      [s.materials, "material"],
      [s.assets, "asset"],
    ] as const
  )
    .filter(([n]) => n > 0)
    .map(([n, what]) => `${n} ${what}${n === 1 ? "" : "s"}`);
  return parts.length === 0 ? "nothing to import" : parts.join(", ");
}

/** Opens the system picker for `source`'s marker file; resolves to its folder, or undefined if cancelled. */
export type SourcePicker = (source: SourceId) => Promise<string | undefined>;

/** The desktop shell's source picker, or undefined in a browser. */
export function systemSourcePicker(): SourcePicker | undefined {
  if (!isTauri()) return undefined;
  return async (source) => {
    const value: unknown = await invoke("pick_import_source", { source });
    if (value === null || value === undefined) return undefined;
    if (typeof value !== "string" || value === "")
      throw new Error(`the import picker returned ${JSON.stringify(value)}`);
    return value;
  };
}
