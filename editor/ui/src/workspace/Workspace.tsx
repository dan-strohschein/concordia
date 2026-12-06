// The tabbed workspace (ADR-0381): the scene viewport first, then open graphs and the task board.
// Graph tabs stay mounted while hidden so each keeps its place and still notices agent edits.
import type { ReactNode } from "react";

import type { EditorSession } from "../engine/session";
import { GraphPanel } from "../graph/GraphPanel";
import { agentRole, roleColors, type StudioState } from "../studio/studio";
import { TaskBoard } from "../studio/TaskBoard";
import { activateTab, closeTab, moveTab, tabId, type Workspace as State } from "./tabs";
import { WorkspaceTabs } from "./WorkspaceTabs";

interface Props {
  session: EditorSession;
  workspace: State;
  onChange: (next: State) => void;
  sceneName: string;
  studio: StudioState;
  /** Tabs with an agent in them, and how a graph panel reports one. */
  agents: ReadonlySet<string>;
  mark: (id: string) => void;
  /** The scene viewport, told whether its tab shows. */
  scene: (active: boolean) => ReactNode;
  /** Editors the "+" menu can open. */
  openable: readonly { label: string; run: () => void }[];
}

const body = (shown: boolean): React.CSSProperties => ({ height: "100%", display: shown ? "block" : "none" });

export function Workspace({ session, workspace, onChange, sceneName, studio, agents, mark, scene, openable }: Props) {
  const roleColor = (actor: string) => roleColors(studio.roles)[agentRole(actor) ?? ""];
  return (
    <div style={{ display: "grid", gridTemplateRows: "auto minmax(0, 1fr)", height: "100%", minHeight: 0 }}>
      <WorkspaceTabs
        workspace={workspace}
        sceneName={sceneName}
        agents={agents}
        onActivate={(id) => onChange(activateTab(workspace, id))}
        onClose={(id) => onChange(closeTab(workspace, id))}
        onMove={(id, to) => onChange(moveTab(workspace, id, to))}
        openable={openable}
      />
      <div style={{ minHeight: 0, position: "relative" }}>
        {workspace.tabs.map((tab) => {
          const id = tabId(tab);
          const shown = workspace.active === id;
          if (tab.kind === "scene")
            return (
              <div key={id} style={body(shown)}>
                {scene(shown)}
              </div>
            );
          if (tab.kind === "graph")
            return (
              <section key={id} aria-label="Graph panel" style={body(shown)}>
                <GraphPanel session={session} path={tab.path} roleColor={roleColor} onAgentEdit={() => mark(id)} />
              </section>
            );
          return (
            shown && (
              <div key={id} style={{ height: "100%", overflow: "auto" }}>
                <TaskBoard session={session} studio={studio} />
              </div>
            )
          );
        })}
      </div>
    </div>
  );
}
