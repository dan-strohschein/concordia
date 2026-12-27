// File → Export… (M19 19.9): starting `package.build`, and checking the engine's `package` events
// and `package.report` answers.
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";

/** Where a build goes unless the author says otherwise, in the project. */
export const DEFAULT_OUT = "dist";

/** How much one kind of data takes in the pack. */
export interface KindSize {
  kind: string;
  entries: number;
  bytes: number;
  packed_bytes: number;
}

/** What a packaging run made, or why it failed. */
export interface PackageReport {
  ok: boolean;
  error?: string;
  game: string;
  version: string;
  dev: boolean;
  bundle?: string;
  archive?: string;
  archive_bytes: number;
  player_bytes: number;
  sizes: KindSize[];
  missing_variants: { variant: string; reason: string }[];
  warnings: string[];
  native_code: string[];
}

/** What `package.report` answers. */
export interface PackageStatus {
  out: string;
  /** The output folder of the build running now, if any. */
  running?: string;
  report?: PackageReport;
  /** Why the last build left no report. */
  error?: string;
}

/** What to build. */
export interface ExportOptions {
  out: string;
  dev: boolean;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;
const isStrings = (v: unknown): v is string[] => Array.isArray(v) && v.every((s) => typeof s === "string");
const optional = <K extends string>(key: K, v: unknown) =>
  (typeof v === "string" ? { [key]: v } : {}) as Partial<Record<K, string>>;

const isSize = (v: unknown): v is KindSize =>
  isRecord(v) &&
  typeof v["kind"] === "string" &&
  (["entries", "bytes", "packed_bytes"] as const).every((k) => typeof v[k] === "number");

const isMissing = (v: unknown): v is PackageReport["missing_variants"][number] =>
  isRecord(v) && typeof v["variant"] === "string" && typeof v["reason"] === "string";

function readReport(v: unknown): PackageReport | undefined {
  if (!isRecord(v) || typeof v["ok"] !== "boolean" || typeof v["dev"] !== "boolean") return undefined;
  const { game, version, archive_bytes, player_bytes, sizes, missing_variants, warnings, native_code } = v;
  if (typeof game !== "string" || typeof version !== "string") return undefined;
  if (typeof archive_bytes !== "number" || typeof player_bytes !== "number") return undefined;
  if (!Array.isArray(sizes) || !sizes.every(isSize)) return undefined;
  if (!Array.isArray(missing_variants) || !missing_variants.every(isMissing)) return undefined;
  if (!isStrings(warnings) || !isStrings(native_code)) return undefined;
  return {
    ok: v["ok"],
    dev: v["dev"],
    game,
    version,
    archive_bytes,
    player_bytes,
    sizes,
    missing_variants,
    warnings,
    native_code,
    ...optional("error", v["error"]),
    ...optional("bundle", v["bundle"]),
    ...optional("archive", v["archive"]),
  };
}

/** Checks a `package.report` answer. */
export function parseStatus(value: unknown): PackageStatus {
  const bad = () => new Error(`package.report returned ${JSON.stringify(value)}`);
  if (!isRecord(value) || typeof value["out"] !== "string") throw bad();
  const running = isRecord(value["running"]) ? value["running"]["out"] : undefined;
  const report = readReport(value["report"]);
  if (isRecord(value["report"]) && report === undefined) throw bad();
  return {
    out: value["out"],
    ...optional("running", running),
    ...optional("error", value["error"]),
    ...(report === undefined ? {} : { report }),
  };
}

/** The last build into `out` (default: the last one anywhere), or the one running. */
export async function packageStatus(session: EditorSession, out?: string): Promise<PackageStatus> {
  return parseStatus(await session.call("package.report", out === undefined ? {} : { out }));
}

/** Starts a build; resolves with its output folder. */
export async function startPackage(session: EditorSession, options: ExportOptions): Promise<string> {
  const r = await session.call<{ out?: unknown }>("package.build", { ...options, actor: EDITOR_ACTOR });
  if (typeof r.out !== "string") throw new Error(`package.build returned ${JSON.stringify(r)}`);
  return r.out;
}

/** The output folder of a finished build, for a `package` event that says so. */
export function finishedPackage(e: Record<string, unknown>): string | undefined {
  if (e["topic"] !== "package" || e["event"] !== "finished") return undefined;
  return typeof e["out"] === "string" ? e["out"] : undefined;
}

/** "12.3 MB": decimal units, as file managers show them. */
export function formatBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return `${unit === 0 ? value : value.toFixed(1)} ${units[unit]}`;
}
