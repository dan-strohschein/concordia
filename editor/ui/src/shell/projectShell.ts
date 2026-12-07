// The desktop shell's project commands (ADR-0382; M18 18.13): the folder picker, and relaunching
// the editor on another project (or none, for the start screen). None in a browser.
import { invoke, isTauri } from "@tauri-apps/api/core";

export interface ProjectShell {
  /** The system folder picker; a project's folder, undefined if cancelled (rejects if not a project). */
  pick(): Promise<string | undefined>;
  /** Relaunches the editor on `project`, or on the start screen when undefined. */
  switchTo(project: string | undefined): Promise<void>;
}

/** Checks `pick_project`'s answer: a folder path, or null when cancelled. */
export function parseProjectPicked(value: unknown): string | undefined {
  if (value === null || value === undefined) return undefined;
  if (typeof value !== "string" || value === "")
    throw new Error(`the project picker returned ${JSON.stringify(value)}`);
  return value;
}

/** The desktop shell's project commands, or undefined in a browser. */
export function tauriProjectShell(): ProjectShell | undefined {
  if (!isTauri()) return undefined;
  return {
    pick: async () => parseProjectPicked(await invoke("pick_project")),
    switchTo: (project) => invoke("switch_project", { project: project ?? null }),
  };
}

/** A project's display name: its folder's. */
export const projectName = (path: string): string => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
