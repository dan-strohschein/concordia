// The page's side of loading first, then the engine (ADR-0382; M18 18.12): the desktop shell
// starts its engine behind the loading screen and answers `engine_status` until it is ready.

declare global {
  interface Window {
    /** Set by the desktop shell: the project it is opening (the engine starts after the page). */
    __CONCORDIA_SHELL__?: { project?: unknown };
  }
}

/** What the shell reports of the engine's start. */
export type EngineStatus =
  | { state: "no_project" }
  | { state: "starting"; project: string }
  | { state: "ready"; url: string; native: boolean; native_input: boolean }
  | { state: "failed"; error: string };

export type ReadyEngine = Extract<EngineStatus, { state: "ready" }>;

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

/** Checks `engine_status`'s answer. */
export function parseEngineStatus(value: unknown): EngineStatus {
  const bad = () => new Error(`the shell sent an engine status it can't read: ${JSON.stringify(value)}`);
  if (!isRecord(value)) throw bad();
  const { state } = value;
  if (state === "no_project") return { state };
  if (state === "starting" && typeof value["project"] === "string") return { state, project: value["project"] };
  if (state === "failed" && typeof value["error"] === "string") return { state, error: value["error"] };
  const { url, native, native_input } = value;
  if (state === "ready" && typeof url === "string" && typeof native === "boolean" && typeof native_input === "boolean")
    return { state, url, native, native_input };
  throw bad();
}

/** Where the wait ends: the engine is ready, or no project is open (the start screen). */
export type Started = ReadyEngine | { state: "no_project" };

/** Asks `status` every `intervalMs` until the engine is ready (or there is no project); rejects with its reason if it failed. */
export async function waitForEngine(status: () => Promise<unknown>, intervalMs = 150): Promise<Started> {
  if (!(intervalMs > 0)) throw new RangeError(`intervalMs must be positive, got ${intervalMs}`);
  for (;;) {
    const s = parseEngineStatus(await status());
    if (s.state === "ready" || s.state === "no_project") return s;
    if (s.state === "failed") throw new Error(s.error);
    await new Promise((resolve) => setTimeout(resolve, intervalMs));
  }
}

/** The project the desktop shell is opening, or undefined outside the shell. */
export function shellProject(): string | undefined {
  const shell = typeof window === "undefined" ? undefined : window.__CONCORDIA_SHELL__;
  if (shell === undefined) return undefined;
  return typeof shell.project === "string" ? shell.project : "";
}
