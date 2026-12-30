// The workspace's tab strip: the scene, then each open editor, with agent presence.
import { useRef, useState } from "react";

import { clipName } from "../anim/clip";
import { animGraphName } from "../animgraph/files";
import { brainName } from "../behavior/files";
import type { IconName } from "../icons/Icon";
import { IconButton } from "../ui/IconButton";
import { dropdown, MenuList, useDismiss } from "../ui/Menu";
import { type TabItem, Tabs } from "../ui/Tabs";
import { tabId, type Workspace, type WorkspaceTab } from "./tabs";

interface Props {
  workspace: Workspace;
  /** The open scene's name, the scene tab's label. */
  sceneName: string;
  /** Ids of the tabs an agent is working in now. */
  agents: ReadonlySet<string>;
  /** Paths of the code tabs with unsaved changes. */
  unsaved?: ReadonlySet<string>;
  onActivate: (id: string) => void;
  onClose: (id: string) => void;
  onMove?: (id: string, to: number) => void;
  /** Editors the "+" menu can open. */
  openable?: readonly { label: string; run: () => void }[];
}

/** `graphs/rockslide.graph.ron` → `rockslide.graph`. */
const graphName = (path: string) => (path.split("/").pop() ?? path).replace(/\.ron$/, "");
/** `scenes/harbour_watch.scene.ron` → `harbour_watch` (scenes often share a display name). */
const sceneFileName = (path: string) => (path.split("/").pop() ?? path).replace(/\.scene\.ron$/, "");

/** The tabs that are always the same: their name and icon. */
const FIXED: Record<"board" | "activity" | "questions", [string, IconName]> = {
  board: ["Task board", "board"],
  activity: ["Agent Activity", "agent"],
  questions: ["Team Questions", "question"],
};

function item(tab: WorkspaceTab, sceneName: string): Omit<TabItem, "agent"> {
  const id = tabId(tab);
  if (tab.kind === "scene") {
    if (tab.path === undefined) return { id, label: sceneName, icon: "scene", closable: false };
    return { id, label: sceneFileName(tab.path), icon: "scene", closable: true };
  }
  if (tab.kind === "graph") return { id, label: graphName(tab.path), icon: "graph", closable: true };
  if (tab.kind === "code") return { id, label: tab.path.split("/").pop() ?? tab.path, icon: "code", closable: true };
  if (tab.kind === "material" || tab.kind === "material-graph") {
    const name = (tab.path.split("/").pop() ?? tab.path).replace(/\.material\.ron$/, "");
    const graph = tab.kind === "material-graph";
    return { id, label: graph ? `${name} graph` : name, icon: graph ? "graph" : "material", closable: true };
  }
  if (tab.kind === "anim") return { id, label: clipName(tab.clip), icon: "anim", closable: true };
  if (tab.kind === "animgraph") return { id, label: animGraphName(tab.path), icon: "person", closable: true };
  if (tab.kind === "behavior") return { id, label: brainName(tab.path), icon: "graph", closable: true };
  if (tab.kind === "profile") return { id, label: `${brainName(tab.path)} profile`, icon: "person", closable: true };
  if (tab.kind === "query") return { id, label: `${brainName(tab.path)} query`, icon: "graph", closable: true };
  const [label, icon] = FIXED[tab.kind];
  return { id, label, icon, closable: true };
}

/** The strip above the workspace's tab bodies. */
export function WorkspaceTabs(props: Props) {
  const { workspace, sceneName, agents, unsaved, onActivate, onClose, onMove, openable = [] } = props;
  const tabs = workspace.tabs.map((t) => {
    const it = item(t, sceneName);
    // Agents edit the scene the engine has open: presence marks "scene", shown on its tab.
    const open = t.kind === "scene" && (t.path === undefined || t.path === workspace.scene);
    const dirty = t.kind === "code" && unsaved?.has(t.path) === true;
    return { ...it, dirty, agent: agents.has(it.id) || (open && agents.has("scene")) };
  });
  return (
    <div style={{ display: "flex", alignItems: "center", gap: "var(--space-1)", background: "var(--c-void)" }}>
      <Tabs
        label="Workspace"
        tabs={tabs}
        active={workspace.active}
        onActivate={onActivate}
        onClose={onClose}
        {...(onMove === undefined ? {} : { onMove })}
      />
      {openable.length > 0 && <OpenMenu items={openable} />}
    </div>
  );
}

/** The "+" button and its menu of editors to open. */
function OpenMenu({ items }: { items: readonly { label: string; run: () => void }[] }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useDismiss(root, open, () => setOpen(false));
  return (
    <div ref={root} style={{ position: "relative" }}>
      <IconButton icon="add" label="Open an editor" pressed={open} onClick={() => setOpen((o) => !o)} />
      {open && <MenuList label="Open an editor" items={[...items]} style={dropdown} onDone={() => setOpen(false)} />}
    </div>
  );
}
