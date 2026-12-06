// The workspace's tabs (ADR-0381): the scene is always first and can't close; drag-and-drop
// editors open beside it, one tab per document.
import { isGraph } from "../files/FileSystem";

/** A dock that can also open as a full-size tab. */
export type PanelKind = "activity" | "questions";

/** What a tab shows. */
export type WorkspaceTab =
  { kind: "scene" } | { kind: "graph"; path: string } | { kind: "board" } | { kind: PanelKind };

/** The open tabs, in order, and which one shows. */
export interface Workspace {
  tabs: readonly WorkspaceTab[];
  active: string;
}

/** A tab's stable id: `scene`, `board`, `activity`, `questions` or `graph:<path>`. */
export const tabId = (tab: WorkspaceTab): string => (tab.kind === "graph" ? `graph:${tab.path}` : tab.kind);

export const INITIAL: Workspace = { tabs: [{ kind: "scene" }], active: "scene" };

const valid = (tab: WorkspaceTab) => tab.kind !== "graph" || (tab.path.trim() !== "" && isGraph(tab.path));

/** Opens `tab` and shows it; a document already open is shown instead of opened twice. */
export function openTab(w: Workspace, tab: WorkspaceTab): Workspace {
  if (!valid(tab)) return w;
  const id = tabId(tab);
  if (w.tabs.some((t) => tabId(t) === id)) return activateTab(w, id);
  return { tabs: [...w.tabs, tab], active: id };
}

/** Shows the tab `id`; an id that isn't open changes nothing. */
export function activateTab(w: Workspace, id: string): Workspace {
  if (w.active === id || !w.tabs.some((t) => tabId(t) === id)) return w;
  return { ...w, active: id };
}

/** Closes the tab `id` (never the scene); closing the shown tab shows its left neighbour. */
export function closeTab(w: Workspace, id: string): Workspace {
  const at = w.tabs.findIndex((t) => tabId(t) === id);
  if (at <= 0) return w;
  const tabs = w.tabs.filter((_, i) => i !== at);
  const left = tabs[at - 1] ?? tabs[0];
  return { tabs, active: w.active === id && left !== undefined ? tabId(left) : w.active };
}

/** Moves the tab `id` to position `to` (clamped; the scene stays first and can't move). */
export function moveTab(w: Workspace, id: string, to: number): Workspace {
  const at = w.tabs.findIndex((t) => tabId(t) === id);
  if (at <= 0 || !Number.isFinite(to)) return w;
  const tab = w.tabs[at];
  if (tab === undefined) return w;
  const rest = w.tabs.filter((_, i) => i !== at);
  const place = Math.min(Math.max(1, Math.trunc(to)), rest.length);
  return { ...w, tabs: [...rest.slice(0, place), tab, ...rest.slice(place)] };
}
