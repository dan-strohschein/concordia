// The workspace's tabs (ADR-0381): scenes first, one tab each, then drag-and-drop editors, one tab
// per document. The engine holds one scene at a time, so scene tabs follow its `scene` events, and
// showing another scene's tab means opening that scene.
import { isClipRef } from "../anim/clip";
import { isAnimGraph } from "../animgraph/files";
import { isProfile, isQuery, mayBeBrain } from "../behavior/files";
import { isCodeFile } from "../code/languages";
import { isGraph } from "../files/FileSystem";
import { isMaterial } from "../material/model";

/** A dock that can also open as a full-size tab. */
export type PanelKind = "activity" | "questions";

/** What a tab shows. A scene tab without a path stands in until the first scene opens. */
export type WorkspaceTab =
  | { kind: "scene"; path?: string }
  | { kind: "graph"; path: string }
  | { kind: "code"; path: string }
  | { kind: "material"; path: string }
  | { kind: "material-graph"; path: string }
  | { kind: "anim"; clip: string }
  | { kind: "animgraph"; path: string }
  | { kind: "behavior"; path: string }
  | { kind: "profile"; path: string }
  | { kind: "query"; path: string }
  | { kind: "board" }
  | { kind: PanelKind };

/** The open tabs, in order, which one shows, and the scene the engine has open. */
export interface Workspace {
  tabs: readonly WorkspaceTab[];
  active: string;
  scene?: string;
}

/** A tab's stable id: `scene`, `scene:<path>`, `board`, `activity`, `questions`, `graph:<path>`, `code:<path>`, `material:<path>`, `material-graph:<path>`, `anim:<clip>`, `animgraph:<path>`, `behavior:<path>`, `profile:<path>` or `query:<path>`. */
export const tabId = (tab: WorkspaceTab): string => {
  if (tab.kind === "graph") return `graph:${tab.path}`;
  if (tab.kind === "code") return `code:${tab.path}`;
  if (tab.kind === "material") return `material:${tab.path}`;
  if (tab.kind === "material-graph") return `material-graph:${tab.path}`;
  if (tab.kind === "anim") return `anim:${tab.clip}`;
  if (tab.kind === "animgraph") return `animgraph:${tab.path}`;
  if (tab.kind === "behavior" || tab.kind === "profile" || tab.kind === "query") return `${tab.kind}:${tab.path}`;
  if (tab.kind === "scene" && tab.path !== undefined) return `scene:${tab.path}`;
  return tab.kind;
};

export const INITIAL: Workspace = { tabs: [{ kind: "scene" }], active: "scene" };

const valid = (tab: WorkspaceTab) => {
  if (tab.kind === "graph") return tab.path.trim() !== "" && isGraph(tab.path);
  if (tab.kind === "code") return isCodeFile(tab.path);
  if (tab.kind === "material" || tab.kind === "material-graph") return isMaterial(tab.path);
  if (tab.kind === "anim") return isClipRef(tab.clip);
  if (tab.kind === "animgraph") return isAnimGraph(tab.path);
  if (tab.kind === "behavior") return mayBeBrain(tab.path);
  if (tab.kind === "profile") return isProfile(tab.path);
  if (tab.kind === "query") return isQuery(tab.path);
  return true;
};

/** The code tab's path for tab id `id`, if it is one. */
export const codePath = (id: string): string | undefined => (id.startsWith("code:") ? id.slice(5) : undefined);
const isScene = (tab: WorkspaceTab | undefined): tab is { kind: "scene"; path?: string } => tab?.kind === "scene";
const sceneCount = (w: Workspace) => w.tabs.filter(isScene).length;
const sceneId = (path: string) => `scene:${path}`;

/** Opens `tab` and shows it; a document already open is shown instead of opened twice. */
export function openTab(w: Workspace, tab: WorkspaceTab): Workspace {
  if (!valid(tab)) return w;
  const id = tabId(tab);
  if (w.tabs.some((t) => tabId(t) === id)) return activateTab(w, id);
  return { ...w, tabs: [...w.tabs, tab], active: id };
}

/** Shows the tab `id`; an id that isn't open changes nothing. */
export function activateTab(w: Workspace, id: string): Workspace {
  if (w.active === id || !w.tabs.some((t) => tabId(t) === id)) return w;
  return { ...w, active: id };
}

/** The engine opened (or created) the scene at `path`: show its tab, adding one if needed. */
export function sceneShown(w: Workspace, path: string): Workspace {
  if (path.trim() === "") return w;
  const id = sceneId(path);
  if (w.tabs.some((t) => tabId(t) === id)) return { ...w, active: id, scene: path };
  const tab = { kind: "scene" as const, path };
  const placeholder = w.tabs.findIndex((t) => isScene(t) && t.path === undefined);
  const tabs =
    placeholder >= 0
      ? w.tabs.map((t, i) => (i === placeholder ? tab : t))
      : [...w.tabs.slice(0, sceneCount(w)), tab, ...w.tabs.slice(sceneCount(w))];
  return { tabs, active: id, scene: path };
}

/** The scene the engine had open at startup: like `sceneShown`, but an editor opened meanwhile stays in front. */
export function sceneFound(w: Workspace, path: string): Workspace {
  if (w.scene !== undefined) return w;
  const shown = sceneShown(w, path);
  return w.active === INITIAL.active ? shown : { ...shown, active: w.active };
}

/** The engine saved its scene to `path` (Save As moves it): the scene's tab follows. */
export function sceneSaved(w: Workspace, path: string): Workspace {
  if (w.scene === undefined || w.scene === path || path.trim() === "") return w;
  const from = sceneId(w.scene);
  const to = sceneId(path);
  const tabs = w.tabs
    .filter((t) => tabId(t) !== to)
    .map((t) => (tabId(t) === from ? { kind: "scene" as const, path } : t));
  return { tabs, active: w.active === from ? to : w.active, scene: path };
}

/**
 * The engine closed the scene at `path`: its tab goes and its neighbour shows (the caller opens it),
 * or, when it was the last scene, the "no scene" tab stands in.
 */
export function sceneClosed(w: Workspace, path: string): Workspace {
  const id = sceneId(path);
  const at = w.tabs.findIndex((t) => tabId(t) === id);
  if (at < 0) return w.scene === path ? { tabs: w.tabs, active: w.active } : w;
  const neighbour = neighbourScene(w, id);
  const rest = w.tabs.filter((_, i) => i !== at);
  const tabs: WorkspaceTab[] = rest.some(isScene) ? rest : [{ kind: "scene" }, ...rest];
  if (w.active !== id) return { tabs, active: w.active };
  return { tabs, active: neighbour === undefined ? "scene" : sceneId(neighbour) };
}

/** The scene to open when tab `id` is clicked: another scene's path, else undefined. */
export function sceneToOpen(w: Workspace, id: string): string | undefined {
  const tab = w.tabs.find((t) => tabId(t) === id);
  if (!isScene(tab) || tab.path === undefined || tab.path === w.scene) return undefined;
  return tab.path;
}

/** The scene to switch to before closing the open scene's tab `id` (its neighbour), if any. */
export function neighbourScene(w: Workspace, id: string): string | undefined {
  const scenes = w.tabs.filter(isScene);
  const at = scenes.findIndex((t) => tabId(t) === id);
  if (at < 0) return undefined;
  return (scenes[at - 1] ?? scenes[at + 1])?.path;
}

/**
 * Closes the tab `id`; closing the shown tab shows its left neighbour. A scene tab closes only
 * when another scene tab stays and the engine has moved off it (see `neighbourScene`).
 */
export function closeTab(w: Workspace, id: string): Workspace {
  const at = w.tabs.findIndex((t) => tabId(t) === id);
  const tab = w.tabs[at];
  if (tab === undefined) return w;
  if (isScene(tab) && (tab.path === undefined || tab.path === w.scene || sceneCount(w) <= 1)) return w;
  const tabs = w.tabs.filter((_, i) => i !== at);
  const left = tabs[Math.max(0, at - 1)];
  return { ...w, tabs, active: w.active === id && left !== undefined ? tabId(left) : w.active };
}

/** Moves the editor tab `id` to position `to` (clamped after the scene tabs, which don't move). */
export function moveTab(w: Workspace, id: string, to: number): Workspace {
  const at = w.tabs.findIndex((t) => tabId(t) === id);
  const tab = w.tabs[at];
  if (tab === undefined || isScene(tab) || !Number.isFinite(to)) return w;
  const rest = w.tabs.filter((_, i) => i !== at);
  const place = Math.min(Math.max(sceneCount(w), Math.trunc(to)), rest.length);
  return { ...w, tabs: [...rest.slice(0, place), tab, ...rest.slice(place)] };
}
