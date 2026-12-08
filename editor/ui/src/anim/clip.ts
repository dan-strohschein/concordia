// The Sequence editor's clip (M20 20.4): what `anim.clip_get` returns, the tab's clip reference
// (a `.clip.ron` path or an imported `asset:<id>#clip/<name>`), and the render request.
import type { MethodAnimClipGetResult } from "../api/generated/MethodAnimClipGetResult";
import type { MethodAnimRenderParams } from "../api/generated/MethodAnimRenderParams";
import type { MethodAnimRenderResult } from "../api/generated/MethodAnimRenderResult";
import type { EditorSession } from "../engine/session";

export type ClipInfo = MethodAnimClipGetResult;
export type RenderResult = MethodAnimRenderResult;

const IMPORTED = /^asset:[^#\s]+#clip\/[^\s]+$/;

/** Whether `ref` names a clip a tab can open. */
export const isClipRef = (ref: string): boolean => ref.endsWith(".clip.ron") || IMPORTED.test(ref);

/** Whether `ref` is an imported clip (its motion is read-only). */
export const isImportedRef = (ref: string): boolean => IMPORTED.test(ref);

/** A clip's display name: the file name without `.clip.ron`, or the imported clip's name. */
export function clipName(ref: string): string {
  if (IMPORTED.test(ref)) return ref.slice(ref.indexOf("#clip/") + 6);
  const file = ref.slice(ref.lastIndexOf("/") + 1);
  return file.endsWith(".clip.ron") ? file.slice(0, -".clip.ron".length) : file;
}

/** Where Create Editable Copy writes by default: `<folder of the model>/<clip>.clip.ron`. */
export function copyPath(ref: string, modelFile: string | undefined): string {
  const folder =
    modelFile === undefined ? "assets/anim/clips" : modelFile.slice(0, Math.max(0, modelFile.lastIndexOf("/")));
  const name = clipName(ref).replace(/[^A-Za-z0-9_-]+/g, "_") || "clip";
  return `${folder === "" ? "" : `${folder}/`}${name}.clip.ron`;
}

/** Reads the clip for the tab. */
export const loadClip = (session: EditorSession, ref: string) => session.call<ClipInfo>("anim.clip_get", { clip: ref });

/** The camera the viewport orbits. */
export interface AnimView {
  yaw: number;
  pitch: number;
  /** Metres; undefined frames the whole character. */
  distance?: number;
}

export const DEFAULT_VIEW: AnimView = { yaw: 30, pitch: 10 };

/** Drags the camera round the character: degrees per pixel. */
export function orbit(view: AnimView, dx: number, dy: number): AnimView {
  const pitch = Math.min(Math.max(view.pitch + dy * 0.4, -89), 89);
  return { ...view, yaw: (((view.yaw - dx * 0.4) % 360) + 360) % 360, pitch };
}

/** Scroll zoom from the framing distance (`fit` metres when none was set yet). */
export function zoom(view: AnimView, deltaY: number, fit = 3): AnimView {
  const from = view.distance ?? fit;
  return { ...view, distance: Math.min(Math.max(from * Math.exp(deltaY * 0.001), 0.2), 100) };
}

/** `anim.render` params for frame `frame` at `width`×`height`; `quick` renders one unsettled frame. */
export function renderParams(
  ref: string,
  frame: number,
  view: AnimView,
  width: number,
  height: number,
  quick: boolean,
  selected?: string,
): MethodAnimRenderParams {
  const size = (n: number) => Math.min(Math.max(Math.round(n), 16), 2048);
  return {
    clip: ref,
    frame,
    yaw: view.yaw,
    pitch: view.pitch,
    ...(view.distance === undefined ? {} : { distance: view.distance }),
    width: size(width),
    height: size(height),
    frames: quick ? 1 : 4,
    overlays: { bones: true, ...(selected === undefined ? {} : { selected }) },
  };
}
