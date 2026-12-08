// The system file picker for scenes and images (the desktop shell's `pick_scene` and
// `pick_image`); none in a browser.
import { invoke, isTauri } from "@tauri-apps/api/core";

/** Opens the picker; resolves to a project-relative path, or undefined if cancelled. */
export type ScenePicker = () => Promise<string | undefined>;
export type FilePicker = ScenePicker;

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

/** The desktop shell's image picker, or undefined in a browser. */
export function systemImagePicker(): FilePicker | undefined {
  if (!isTauri()) return undefined;
  return async () => parsePicked(await invoke("pick_image"));
}
