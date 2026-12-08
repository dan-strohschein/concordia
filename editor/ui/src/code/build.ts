// Build & Reload from a code tab (ADR-0384): which script module a file belongs to, starting a
// build, and reading the engine's `build` events.
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";

/** A script module the project declares, as `script.modules` lists it. */
export interface ScriptModule {
  path: string;
  kind: string;
  /** The crate Build & Reload builds, when the module has a `source`. */
  crateDir?: string;
  loaded: boolean;
  error?: string;
}

/** One compiler message at its place. */
export interface Diagnostic {
  path: string;
  line: number;
  column: number;
  severity: "error" | "warning";
  message: string;
}

/** A `build` event: a build started, or finished with its messages. */
export type BuildEvent =
  | { event: "started"; module: string }
  | { event: "finished"; module: string; ok: boolean; reloaded: boolean; error?: string; diagnostics: Diagnostic[] };

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

/** The project's script modules. */
export async function scriptModules(session: EditorSession): Promise<ScriptModule[]> {
  const r = await session.call<{ modules?: unknown }>("script.modules");
  if (!Array.isArray(r.modules)) return [];
  return r.modules.filter(isRecord).flatMap((m) => {
    if (typeof m["path"] !== "string" || typeof m["kind"] !== "string") return [];
    return [
      {
        path: m["path"],
        kind: m["kind"],
        loaded: m["loaded"] === true,
        ...(typeof m["crate_dir"] === "string" ? { crateDir: m["crate_dir"] } : {}),
        ...(typeof m["error"] === "string" ? { error: m["error"] } : {}),
      },
    ];
  });
}

/** The buildable module `path` belongs to: the one whose crate folder holds it. */
export function moduleFor(path: string, modules: readonly ScriptModule[]): ScriptModule | undefined {
  return modules.find((m) => m.crateDir !== undefined && path.startsWith(`${m.crateDir}/`));
}

/** Starts building the module that `path` belongs to; resolves with the module's file. */
export async function startBuild(session: EditorSession, path: string): Promise<string> {
  const r = await session.call<{ module?: unknown }>("script.build", { path, actor: EDITOR_ACTOR });
  if (typeof r.module !== "string") throw new TypeError("script.build: no module");
  return r.module;
}

function diagnostic(v: unknown): Diagnostic | undefined {
  if (!isRecord(v)) return undefined;
  const { path, line, column, severity, message } = v;
  if (typeof path !== "string" || typeof message !== "string") return undefined;
  if (typeof line !== "number" || typeof column !== "number") return undefined;
  if (severity !== "error" && severity !== "warning") return undefined;
  return { path, line, column, severity, message };
}

/** A `build` topic event, checked; undefined for anything else. */
export function readBuildEvent(e: Record<string, unknown>): BuildEvent | undefined {
  if (e["topic"] !== "build" || typeof e["module"] !== "string") return undefined;
  const module = e["module"];
  if (e["event"] === "started") return { event: "started", module };
  if (e["event"] !== "finished") return undefined;
  const diagnostics = Array.isArray(e["diagnostics"]) ? e["diagnostics"].flatMap((d) => diagnostic(d) ?? []) : [];
  return {
    event: "finished",
    module,
    ok: e["ok"] === true,
    reloaded: e["reloaded"] === true,
    diagnostics,
    ...(typeof e["error"] === "string" ? { error: e["error"] } : {}),
  };
}

/** A finished build in a few words. */
export function buildSummary(b: Extract<BuildEvent, { event: "finished" }>): string {
  const errors = b.diagnostics.filter((d) => d.severity === "error").length;
  const warnings = b.diagnostics.length - errors;
  const counts = [
    errors && `${errors} error${errors === 1 ? "" : "s"}`,
    warnings && `${warnings} warning${warnings === 1 ? "" : "s"}`,
  ]
    .filter(Boolean)
    .join(", ");
  if (b.ok && b.reloaded) return counts === "" ? "Built and reloaded" : `Built and reloaded (${counts})`;
  if (b.ok) return `Built, but not reloaded: ${b.error ?? "unknown reason"}`;
  return counts === "" ? `Build failed: ${b.error ?? "unknown reason"}` : `Build failed: ${counts}`;
}

/** A document position for 1-based `line` and `column`, clamped into a text of `lines` lines. */
export function positionOf(
  doc: { lines: number; line: (n: number) => { from: number; length: number } },
  line: number,
  column: number,
): number {
  const at = doc.line(Math.min(Math.max(1, line), doc.lines));
  return at.from + Math.min(Math.max(0, column - 1), at.length);
}
