// The system file picker for scenes (the desktop shell's `pick_scene`); none in a browser.
import { invoke, isTauri } from "@tauri-apps/api/core";

/** Opens the picker; resolves to a project-relative scene path, or undefined if cancelled. */
export type ScenePicker = () => Promise<string | undefined>;

/** Checks `pick_scene`'s answer: a non-empty path, or null when cancelled. */
export function parsePicked(value: unknown): string | undefined {
  if (value === null || value === undefined) return undefined;
  if (typeof value !== "string" || value === "") throw new Error(`the file picker returned ${JSON.stringify(value)}`);
  return value;
}

/** The desktop shell's scene picker, or undefined in a browser. */
export function systemScenePicker(): ScenePicker | undefined {
  if (!isTauri()) return undefined;
  return async () => parsePicked(await invoke("pick_scene"));
}
