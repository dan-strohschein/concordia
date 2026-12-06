// The tabbed workspace (ADR-0381): the scene viewport first, then open graphs, the task board and the
// agent docks (Agent Activity, Team Questions) at full size.
// Graph tabs stay mounted while hidden so each keeps its place and still notices agent edits.
import type { ReactNode } from "react";

import type { EditorSession } from "../engine/session";
import { GraphPanel } from "../graph/GraphPanel";
import { agentRole, roleColors, type StudioState } from "../studio/studio";
import { TaskBoard } from "../studio/TaskBoard";
import { activateTab, closeTab, moveTab, type PanelKind, tabId, type Workspace as State } from "./tabs";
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
  /** A dock's full-size view (Agent Activity, Team Questions), shown in its tab. */
  panel: (kind: PanelKind) => ReactNode;
  /** Editors the "+" menu can open. */
  openable: readonly { label: string; run: () => void }[];
}

const body = (shown: boolean): React.CSSProperties => ({ height: "100%", display: shown ? "block" : "none" });

export function Workspace(props: Props) {
  const { session, workspace, onChange, sceneName, studio, agents, mark, scene, panel, openable } = props;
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
              <section key={id} aria-label="Graph panel" className="cn-dock" style={body(shown)}>
                <GraphPanel session={session} path={tab.path} roleColor={roleColor} onAgentEdit={() => mark(id)} />
              </section>
            );
          return (
            shown && (
              <div
                key={id}
                className={tab.kind === "board" ? "cn-dock" : undefined}
                style={{ height: "100%", overflow: "auto", padding: tab.kind === "board" ? 8 : 0 }}
              >
                {tab.kind === "board" ? <TaskBoard session={session} studio={studio} /> : panel(tab.kind)}
              </div>
            )
          );
        })}
      </div>
    </div>
  );
}
