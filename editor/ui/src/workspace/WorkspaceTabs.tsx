// The workspace's tab strip: the scene, then each open editor, with agent presence.
import { useRef, useState } from "react";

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
  onActivate: (id: string) => void;
  onClose: (id: string) => void;
  onMove?: (id: string, to: number) => void;
  /** Editors the "+" menu can open. */
  openable?: readonly { label: string; run: () => void }[];
}

/** `graphs/rockslide.graph.ron` → `rockslide.graph`. */
const graphName = (path: string) => (path.split("/").pop() ?? path).replace(/\.ron$/, "");

function item(tab: WorkspaceTab, sceneName: string): Omit<TabItem, "agent"> {
  const [label, icon, closable]: [string, IconName, boolean] =
    tab.kind === "scene"
      ? [sceneName, "scene", false]
      : tab.kind === "graph"
        ? [graphName(tab.path), "graph", true]
        : ["Task board", "board", true];
  return { id: tabId(tab), label, icon, closable };
}

/** The strip above the workspace's tab bodies. */
export function WorkspaceTabs({ workspace, sceneName, agents, onActivate, onClose, onMove, openable = [] }: Props) {
  const tabs = workspace.tabs.map((t) => {
    const it = item(t, sceneName);
    return { ...it, agent: agents.has(it.id) };
  });
  return (
    <div style={{ display: "flex", alignItems: "center", gap: "var(--space-1)" }}>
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
