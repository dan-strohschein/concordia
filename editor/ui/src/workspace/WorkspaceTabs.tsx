// The workspace's tab strip: the scene, then each open editor, with agent presence.
import type { IconName } from "../icons/Icon";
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
export function WorkspaceTabs({ workspace, sceneName, agents, onActivate, onClose }: Props) {
  const tabs = workspace.tabs.map((t) => {
    const it = item(t, sceneName);
    return { ...it, agent: agents.has(it.id) };
  });
  return <Tabs label="Workspace" tabs={tabs} active={workspace.active} onActivate={onActivate} onClose={onClose} />;
}
