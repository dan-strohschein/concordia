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

/** How the preview scene looks (Preview Scene Settings). */
export interface SceneSettings {
  lighting: "studio" | "outdoor" | "night";
  background: "sky" | "dark" | "checker";
  floor: boolean;
  /** Draw the skeleton over the character. */
  bones: boolean;
}

export const DEFAULT_SCENE: SceneSettings = { lighting: "studio", background: "dark", floor: true, bones: true };

/** What one viewport frame shows. */
export interface Shot {
  clip: string;
  frame: number;
  view: AnimView;
  width: number;
  height: number;
  /** One unsettled frame (playing or moving) instead of a settled one. */
  quick: boolean;
  scene?: SceneSettings | undefined;
  /** The model to draw (default: what the clip leads to). */
  mesh?: string | undefined;
  /** The bone drawn highlighted. */
  selected?: string | undefined;
  /** Control values (channel → value) over the clip's. */
  controls?: Record<string, number> | undefined;
  /** Bone layer values (channel → value) as if keyed at `frame` (text clips). */
  layers?: Record<string, number> | undefined;
}

/** `anim.render` params for a shot (sizes held to 16..=2048). */
export function renderParams(shot: Shot): MethodAnimRenderParams {
  const size = (n: number) => Math.min(Math.max(Math.round(n), 16), 2048);
  const scene = shot.scene ?? DEFAULT_SCENE;
  return {
    clip: shot.clip,
    frame: shot.frame,
    yaw: shot.view.yaw,
    pitch: shot.view.pitch,
    ...(shot.view.distance === undefined ? {} : { distance: shot.view.distance }),
    ...(shot.mesh === undefined ? {} : { mesh: shot.mesh }),
    ...(shot.controls === undefined || Object.keys(shot.controls).length === 0 ? {} : { controls: shot.controls }),
    ...(shot.layers === undefined || Object.keys(shot.layers).length === 0 ? {} : { layers: shot.layers }),
    width: size(shot.width),
    height: size(shot.height),
    frames: shot.quick ? 1 : 4,
    lighting: scene.lighting,
    background: scene.background,
    floor: scene.floor,
    overlays: { bones: scene.bones, ...(shot.selected === undefined ? {} : { selected: shot.selected }) },
  };
}

/** The model an imported clip comes from (`asset:<id>` of `asset:<id>#clip/<name>`). */
export const modelOf = (ref: string): string | undefined =>
  isImportedRef(ref) ? ref.slice(0, ref.indexOf("#")) : undefined;
