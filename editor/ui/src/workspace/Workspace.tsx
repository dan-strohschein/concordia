// The tabbed workspace (ADR-0381): a tab per scene (sharing the one viewport, which shows the
// engine's open scene), then open graphs, the task board and the agent docks (Agent Activity, Team
// Questions) at full size.
// Graph and code tabs stay mounted while hidden so each keeps its place (and a code tab its text
// and undo history); closing a code tab with unsaved changes asks first.
import { lazy, type ReactNode, Suspense, useState } from "react";

import type { CodeSettings } from "../code/codeSettings";
import { type CodeDocuments, useUnsaved } from "../code/documents";
import type { EditorSession } from "../engine/session";
import { UnsavedDialog } from "../files/dialogs";

// CodeMirror loads with the first code tab, not with the editor.
const CodePanel = lazy(async () => ({ default: (await import("../code/CodePanel")).CodePanel }));
const MaterialEditor = lazy(async () => ({ default: (await import("../material/MaterialEditor")).MaterialEditor }));
const MaterialGraph = lazy(async () => ({ default: (await import("../material/MaterialGraph")).MaterialGraph }));
const AnimEditor = lazy(async () => ({ default: (await import("../anim/AnimEditor")).AnimEditor }));
const AnimGraphEditor = lazy(async () => ({
  default: (await import("../animgraph/AnimGraphEditor")).AnimGraphEditor,
}));
const ProfilePanel = lazy(async () => ({ default: (await import("../behavior/ProfilePanel")).ProfilePanel }));
const QueryPanel = lazy(async () => ({ default: (await import("../behavior/QueryPanel")).QueryPanel }));
const BrainPanel = lazy(async () => ({ default: (await import("../behavior/BrainPanel")).BrainPanel }));
import { GraphPanel } from "../graph/GraphPanel";
import { Icon } from "../icons/Icon";
import { agentRole, roleColors, type StudioState } from "../studio/studio";
import { TaskBoard } from "../studio/TaskBoard";
import { Button } from "../ui/Button";
import {
  activateTab,
  closeTab,
  codePath,
  moveTab,
  neighbourScene,
  openTab,
  type PanelKind,
  sceneShown,
  sceneToOpen,
  tabId,
  type Workspace as State,
} from "./tabs";
import { WorkspaceTabs } from "./WorkspaceTabs";

interface Props {
  session: EditorSession;
  workspace: State;
  /** A new workspace, or an update of the latest one (for changes that wait on the engine). */
  onChange: (next: State | ((latest: State) => State)) => void;
  /** Opens the scene at `path` in the engine; false if the user cancelled or it failed. */
  onSwitchScene: (path: string) => Promise<boolean>;
  /** Closes the engine's open scene (its tab was the last scene tab's close button). */
  onCloseScene?: () => void;
  /** The open scene's name, for the tab shown before any scene opens. */
  sceneName: string;
  studio: StudioState;
  /** Tabs with an agent in them, and how a graph panel reports one. */
  agents: ReadonlySet<string>;
  mark: (id: string) => void;
  /** The scene viewport, told whether its tab shows. */
  scene: (active: boolean) => ReactNode;
  /** The actor picked in the game. */
  watched?: string | undefined;
  /** A dock's full-size view (Agent Activity, Team Questions), shown in its tab. */
  panel: (kind: PanelKind) => ReactNode;
  /** Editors the "+" menu can open. */
  openable: readonly { label: string; run: () => void }[];
  /** The open code tabs' unsaved state and actions. */
  code: CodeDocuments;
  /** How code tabs show and indent text. */
  codeSettings: CodeSettings;
}

const body = (shown: boolean): React.CSSProperties => ({ height: "100%", display: shown ? "block" : "none" });

export function Workspace(props: Props) {
  const { session, workspace, onChange, onSwitchScene, onCloseScene, sceneName, studio, agents, mark } = props;
  const { scene, panel, openable, code, codeSettings } = props;
  const unsaved = useUnsaved(code);
  const [asking, setAsking] = useState<string>();
  const roleColor = (actor: string) => roleColors(studio.roles)[agentRole(actor) ?? ""];
  const activate = (id: string) => {
    const path = sceneToOpen(workspace, id);
    if (path === undefined) onChange(activateTab(workspace, id));
    else void onSwitchScene(path);
  };
  const close = (id: string) => {
    const path = codePath(id);
    if (path !== undefined && unsaved.has(path)) return setAsking(id);
    closeNow(id);
  };
  const answer = async (choice: "save" | "discard" | "cancel") => {
    const id = asking;
    setAsking(undefined);
    const path = id === undefined ? undefined : codePath(id);
    if (id === undefined || path === undefined || choice === "cancel") return;
    if (choice === "save" && !(await code.actionsFor(path)?.save())) return;
    onChange((latest) => closeTab(latest, id));
  };
  const closeNow = (id: string) => {
    const open = workspace.scene !== undefined && id === `scene:${workspace.scene}`;
    const next = open ? neighbourScene(workspace, id) : undefined;
    if (open && next === undefined) return onCloseScene?.();
    if (next === undefined) return onChange(closeTab(workspace, id));
    // The engine moves to the neighbour first; its answer can beat its `opened` event, so mark it here.
    void onSwitchScene(next).then(
      (switched) => switched && onChange((latest) => closeTab(sceneShown(latest, next), id)),
    );
  };
  const sceneShows = workspace.tabs.some((t) => t.kind === "scene" && tabId(t) === workspace.active);
  return (
    <div
      style={{
        display: "grid",
        gridTemplateRows: "auto minmax(0, 1fr)",
        gridTemplateColumns: "minmax(0, 1fr)",
        height: "100%",
        minHeight: 0,
      }}
    >
      <WorkspaceTabs
        workspace={workspace}
        sceneName={sceneName}
        agents={agents}
        unsaved={unsaved}
        onActivate={activate}
        onClose={close}
        onMove={(id, to) => onChange(moveTab(workspace, id, to))}
        openable={openable}
      />
      <div style={{ minHeight: 0, position: "relative" }}>
        <div style={body(sceneShows)}>{scene(sceneShows)}</div>
        {workspace.tabs.map((tab) => {
          const id = tabId(tab);
          const shown = workspace.active === id;
          if (tab.kind === "scene") return null;
          if (tab.kind === "code")
            return (
              <section key={id} aria-label="Code panel" className="cn-dock" style={body(shown)}>
                <Suspense fallback={<p style={{ padding: "var(--space-3)", color: "var(--c-haze)" }}>Opening…</p>}>
                  <CodePanel
                    session={session}
                    path={tab.path}
                    docs={code}
                    shown={shown}
                    onRequestClose={() => close(id)}
                    settings={codeSettings}
                    onOpenFile={(file) => onChange((latest) => openTab(latest, { kind: "code", path: file }))}
                  />
                </Suspense>
              </section>
            );
          if (tab.kind === "material")
            return (
              <section key={id} aria-label="Material panel" className="cn-dock" style={body(shown)}>
                <Suspense fallback={<p style={{ padding: "var(--space-3)", color: "var(--c-haze)" }}>Opening…</p>}>
                  <MaterialEditor
                    session={session}
                    path={tab.path}
                    shown={shown}
                    actions={
                      <Button
                        variant="primary"
                        onClick={() =>
                          onChange((latest) => openTab(latest, { kind: "material-graph", path: tab.path }))
                        }
                      >
                        <Icon name="graph" size={12} /> Edit in Graph
                      </Button>
                    }
                  />
                </Suspense>
              </section>
            );
          if (tab.kind === "material-graph")
            return (
              <section key={id} aria-label="Material graph panel" className="cn-dock" style={body(shown)}>
                <Suspense fallback={<p style={{ padding: "var(--space-3)", color: "var(--c-haze)" }}>Opening…</p>}>
                  <MaterialGraph session={session} path={tab.path} shown={shown} />
                </Suspense>
              </section>
            );
          if (tab.kind === "anim")
            return (
              <section key={id} aria-label="Animation panel" className="cn-dock" style={body(shown)}>
                <Suspense fallback={<p style={{ padding: "var(--space-3)", color: "var(--c-haze)" }}>Opening…</p>}>
                  <AnimEditor
                    session={session}
                    clip={tab.clip}
                    shown={shown}
                    onOpenClip={(clip) => onChange((latest) => openTab(latest, { kind: "anim", clip }))}
                  />
                </Suspense>
              </section>
            );
          if (tab.kind === "animgraph")
            return (
              <section key={id} aria-label="Animation Blueprint panel" className="cn-dock" style={body(shown)}>
                <Suspense fallback={<p style={{ padding: "var(--space-3)", color: "var(--c-haze)" }}>Opening…</p>}>
                  <AnimGraphEditor session={session} path={tab.path} shown={shown} />
                </Suspense>
              </section>
            );
          if (tab.kind === "behavior")
            return (
              <section key={id} aria-label="Behavior panel" className="cn-dock" style={body(shown)}>
                <Suspense fallback={<p style={{ padding: "var(--space-3)", color: "var(--c-haze)" }}>Opening…</p>}>
                  <BrainPanel
                    session={session}
                    path={tab.path}
                    onOpenGraph={() => onChange((latest) => openTab(latest, { kind: "graph", path: tab.path }))}
                    onOpenBrain={(path) => onChange((latest) => openTab(latest, { kind: "behavior", path }))}
                    onAgentEdit={() => mark(id)}
                    active={shown}
                    watched={props.watched}
                  />
                </Suspense>
              </section>
            );
          if (tab.kind === "profile" || tab.kind === "query")
            return (
              <section
                key={id}
                aria-label={tab.kind === "profile" ? "Profile panel" : "Position query panel"}
                className="cn-dock"
                style={body(shown)}
              >
                <Suspense fallback={<p style={{ padding: "var(--space-3)", color: "var(--c-haze)" }}>Opening…</p>}>
                  {tab.kind === "query" ? (
                    <QueryPanel session={session} path={tab.path} onAgentEdit={() => mark(id)} />
                  ) : (
                    <ProfilePanel
                      session={session}
                      path={tab.path}
                      onOpenBrain={(path) => onChange((latest) => openTab(latest, { kind: "behavior", path }))}
                      onAgentEdit={() => mark(id)}
                    />
                  )}
                </Suspense>
              </section>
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
      {asking !== undefined && (
        <UnsavedDialog scene={asking.split("/").pop() ?? asking} onChoose={(c) => void answer(c)} />
      )}
    </div>
  );
}
