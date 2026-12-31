// The editor window, laid out like Godot 4 (docs/design/editor-ux.md): menu bar with run controls,
// Scene + FileSystem docks on the left, the viewport in the center, the Inspector on the right and
// the Output panel at the bottom, plus the Agent Activity dock under the Inspector. Under the
// Inspector, the Fracture panel shows for a selected mesh and Garment paint for a wearer. In Agent Studio
// projects the bottom panel also has a Studio tab (ADR-0083). The center is a tabbed workspace
// (ADR-0381): the scene, then graphs and the task board as tabs. Shortcuts follow Godot.
import { useCallback, useEffect, useMemo, useState } from "react";

import { Activity } from "../activity/Activity";
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { graphTab } from "../behavior/open";
import { useNewAiFile } from "../behavior/useNewAiFile";
import { useActorOf } from "../behavior/useActorOf";
import { WatchLink } from "../behavior/WatchLink";
import { FileSystem } from "../files/FileSystem";
import { FracturePanel } from "../fracture/FracturePanel";
import { PAINT_LAYER } from "../garment/brush";
import { GarmentPaint } from "../garment/GarmentPaint";
import type { PaintBrush } from "../garment/stroke";
import { Inspector } from "../inspector/Inspector";
import { Outliner } from "../outliner/Outliner";
import { escalated } from "../questions/questions";
import { TeamDesk, Threads } from "../questions/TeamQuestions";
import { useTeamQuestions } from "../questions/questions";
import { NetworkPanel } from "../network/NetworkPanel";
import { usePlaytest } from "../network/usePlaytest";
import { Output } from "../output/Output";
import { CueContext } from "../sound/context";
import { soundMenuItems } from "../sound/menu";
import { useSound } from "../sound/useSound";
import { StudioPanel } from "../studio/StudioPanel";
import { useStudio } from "../studio/studio";
import { DockHeader } from "../ui/DockHeader";
import { IconButton } from "../ui/IconButton";
import { Tabs } from "../ui/Tabs";
import { isNative } from "../viewport/native";
import { Viewport } from "../viewport/Viewport";
import { ALL_DOCKS, offeredDocks, visibleDocks, windowGrid, type DockSet } from "./docks";
import type { Menu } from "./MenuBar";
import { StatusBar } from "./StatusBar";
import { RunToolbar, type RunMethod } from "./RunToolbar";
import "./shell.css";
import { TitleBar } from "./TitleBar";
import { useSceneMenu } from "./useSceneMenu";
import { CodeDocuments } from "../code/documents";
import { useCodeSettings } from "../code/codeSettings";
import { useCodeGuard } from "../code/useCodeGuard";
import { CodeKeys } from "./CodeKeys";
import { isTyping } from "../ui/typing";
import { codePath, openTab, type WorkspaceTab } from "../workspace/tabs";
import { useSceneTabs } from "../workspace/useSceneTabs";
import { sceneDockTitle, useProjectName } from "./project";
import { browserStore } from "../files/recent";
import { tauriProjectShell } from "./projectShell";
import { useFileMenu } from "./useFileMenu";
import { useProjectMenu } from "./useProjectMenu";
import { EditorSettings } from "./EditorSettings";
import { ViewportControls } from "./ViewportControls";
import { useNavSettings } from "../viewport/useNavSettings";
import { usePresence } from "../workspace/usePresence";
import { workingAgents } from "../workspace/presence";
import { Workspace } from "../workspace/Workspace";

/** The desktop shell's project commands and the store for recent projects (none in tests). */
const projectShell = tauriProjectShell();
const projectStore = browserStore();

/** The bottom panel's tabs and their icons. */
const BOTTOM = { Output: "view", Network: "network", Studio: "agent" } as const;
type BottomTab = keyof typeof BOTTOM;
const BOTTOM_TABS = Object.keys(BOTTOM) as BottomTab[];

export function Editor({ session }: { session: EditorSession }) {
  const [selected, setSelected] = useState<string>();
  // A material or rig picked in the FileSystem dock; selecting an entity shows the entity again.
  const [file, setFile] = useState<string>();
  const selectEntity = useCallback((id: string | undefined) => {
    setFile(undefined);
    setSelected(id);
  }, []);
  const [world, setWorld] = useState<"edit" | "play">("edit");
  const code = useMemo(() => new CodeDocuments(), []);
  const codeGuard = useCodeGuard(code);
  const scene = useSceneMenu(session, codeGuard);
  const [shown, setShown] = useState<DockSet>(ALL_DOCKS);
  const [grid, setGrid] = useState(true);
  // What the Fracture and Garment paint panels ask the viewport for.
  const [fractureLayers, setFractureLayers] = useState<string[]>([]);
  const [paintTool, setPaintTool] = useState<PaintBrush>();
  const panelLayers = useMemo(
    () => [...fractureLayers, ...(paintTool === undefined ? [] : [PAINT_LAYER])],
    [fractureLayers, paintTool],
  );
  const team = useTeamQuestions(session);
  const studio = useStudio(session);
  const teamMode = studio.teamMode || team.teamMode;
  const [bottom, setBottom] = useState<BottomTab>("Studio");
  const [workspace, setWorkspace] = useSceneTabs(session, (path) => void scene.switchScene(path));
  const project = useProjectName(session);
  const projectMenu = useProjectMenu(session, scene.mayClose, projectShell, projectStore);
  const fileMenu = useFileMenu(session);
  const open = useCallback((tab: WorkspaceTab) => setWorkspace((w) => openTab(w, tab)), [setWorkspace]);
  const openGraph = useCallback((path: string) => void graphTab(session, path).then(open), [session, open]);
  const openCode = useCallback((path: string) => open({ kind: "code", path }), [open]);
  const openMaterial = useCallback((path: string) => open({ kind: "material", path }), [open]);
  const openClip = useCallback((clip: string) => open({ kind: "anim", clip }), [open]);
  const openAnimGraph = useCallback((path: string) => open({ kind: "animgraph", path }), [open]);
  const newAiFile = useNewAiFile(session, workspace.active, open);
  const activeCode = codePath(workspace.active);
  const presence = usePresence(session, studio.tasks);
  const openable = [
    ...(studio.teamMode ? [{ label: "Task board", run: () => open({ kind: "board" }) }] : []),
    { label: "Agent Activity", run: () => open({ kind: "activity" }) },
    ...(teamMode ? [{ label: "Team Questions", run: () => open({ kind: "questions" }) }] : []),
  ];
  const sound = useSound(session);
  const { nav, setNav } = useNavSettings();
  const { code: codeSettings, setCode: setCodeSettings } = useCodeSettings();
  const [dialog, setDialog] = useState<"settings" | "controls" | "codeKeys">();
  const revealQuestions = useCallback(() => setShown((s) => ({ ...s, "Team Questions": true })), []);
  const playtest = usePlaytest(session);
  const offered = { teamMode, networked: playtest.networked };
  const visible = visibleDocks(shown, offered);

  const bottomTabs = BOTTOM_TABS.filter((d) => visible[d]);
  const bottomTab = bottomTabs.includes(bottom) ? bottom : bottomTabs[0];
  const layout = windowGrid(visible);
  const act = (method: string, params: Record<string, unknown> = {}) =>
    void session.call(method, { ...params, actor: EDITOR_ACTOR });
  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      // A code tab undoes its own typing (ADR-0384).
      if (!mod || isTyping(e)) return;
      if (e.key.toLowerCase() === "z") {
        e.preventDefault();
        act(e.shiftKey ? "txn.redo" : "txn.undo");
      }
    };
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  });
  // With a code tab showing, Undo and Redo are its own, and its file can be saved or closed.
  const codeActions = activeCode === undefined ? undefined : code.actionsFor(activeCode);
  const fileName = activeCode?.split("/").pop();
  const editMenu: Menu = {
    label: "Edit",
    items: [
      { label: "Undo", shortcut: "⌘Z", run: () => (codeActions ? codeActions.undo() : act("txn.undo")) },
      { label: "Redo", shortcut: "⇧⌘Z", run: () => (codeActions ? codeActions.redo() : act("txn.redo")) },
      ...(codeActions === undefined || activeCode === undefined
        ? []
        : [
            "separator" as const,
            { label: `Save ${fileName ?? "File"}`, shortcut: "⌘S", run: () => void codeActions.save() },
            { label: "Save All Files", run: () => void code.saveAll() },
            {
              label: `Close ${fileName ?? "File"}`,
              shortcut: "⌘W",
              run: codeActions.close,
            },
          ]),
    ],
  };
  const viewMenu: Menu = {
    label: "View",
    items: [
      ...offeredDocks(offered).map((d) => ({
        label: d,
        checked: shown[d],
        run: () => setShown((s) => ({ ...s, [d]: !s[d] })),
      })),
      "separator",
      { label: "Grid", checked: grid, run: () => setGrid((g) => !g) },
    ],
  };
  const thinker = useActorOf(session, world === "play" ? selected : undefined);
  const playWithClients = async () => {
    setShown((s) => ({ ...s, Network: true }));
    setBottom("Network");
    if (await playtest.start()) setWorld("play");
  };
  const runCommand = (method: RunMethod) => {
    // Paused play goes on as it was; new play may bring clients.
    if (method === "sim.play" && world === "edit" && playtest.windows > 0) return void playWithClients();
    const params = method === "sim.step" ? { ticks: 1 } : {};
    void session.call(method, params).then(() => setWorld(method === "sim.stop" ? "edit" : "play"));
  };
  return (
    <CueContext.Provider value={sound.cue}>
      <div
        style={{
          display: "grid",
          gridTemplateRows: layout.rows,
          gridTemplateColumns: layout.columns,
          height: "100vh",
          background: isNative() ? "transparent" : "var(--c-void)",
          color: "var(--c-starlight)",
          font: "var(--size-base) var(--font-ui)",
        }}
      >
        <TitleBar
          menus={[
            { ...fileMenu.menu, items: [...newAiFile.items, "separator", ...fileMenu.menu.items] },
            scene.menu,
            editMenu,
            viewMenu,
            ...(openable.length > 0 ? [{ label: "Studio", items: openable }] : []),
            projectMenu.menu,
            { label: "Debug", items: [] },
            {
              label: "Editor",
              items: [
                { label: "Settings…", run: () => setDialog("settings") },
                "separator",
                ...soundMenuItems(sound.settings, sound.setSettings),
              ],
            },
            {
              label: "Help",
              items: [
                { label: "Viewport Controls", run: () => setDialog("controls") },
                { label: "Code Editor Keys", run: () => setDialog("codeKeys") },
              ],
            },
          ]}
          sceneFile={scene.file}
          agents={studio.teamMode ? workingAgents(studio.tasks) : 0}
          questions={team.teamMode ? escalated(team.questions).length : 0}
          error={scene.error ?? projectMenu.error}
        >
          <RunToolbar
            playing={world === "play"}
            onRun={runCommand}
            clients={playtest.networked ? { count: playtest.windows, onChoose: playtest.setWindows } : undefined}
          />
        </TitleBar>
        <div style={{ display: "grid", gridAutoRows: "minmax(0, 1fr)", minHeight: 0 }}>
          {shown.Scene && (
            <section
              className="cn-dock"
              style={{ display: "flex", flexDirection: "column", overflow: "hidden" }}
              aria-label="Scene dock"
            >
              <DockHeader title={sceneDockTitle(project)} icon="scene" />
              <Outliner session={session} selected={selected} onSelect={selectEntity} />
            </section>
          )}
          {shown.FileSystem && (
            <section className="cn-dock" aria-label="FileSystem dock">
              <DockHeader title="FileSystem" icon="folder" />
              <FileSystem
                session={session}
                onOpenScene={scene.openScene}
                onOpenGraph={openGraph}
                onOpenCode={openCode}
                onOpenMaterial={openMaterial}
                onOpenClip={openClip}
                onOpenAnimGraph={openAnimGraph}
                onSelectFile={setFile}
                selected={file}
              />
            </section>
          )}
        </div>
        <main style={{ minHeight: 0, minWidth: 0 }}>
          <Workspace
            session={session}
            workspace={workspace}
            onChange={setWorkspace}
            onSwitchScene={scene.switchScene}
            onCloseScene={scene.closeScene}
            sceneName={scene.name ?? "No scene open"}
            watched={thinker?.id}
            studio={studio}
            agents={presence.agents}
            mark={presence.mark}
            openable={openable}
            code={code}
            codeSettings={codeSettings}
            panel={(kind) =>
              kind === "activity" ? (
                <section aria-label="Agent Activity tab" className="cn-dock" style={{ height: "100%" }}>
                  <Activity session={session} onSelect={selectEntity} studio={studio} />
                </section>
              ) : (
                <section aria-label="Team Questions tab" className="cn-dock" style={{ height: "100%" }}>
                  <Threads session={session} team={team} focus={undefined} />
                </section>
              )
            }
            scene={(active) => (
              <Viewport
                session={session}
                world={world}
                selected={selected}
                onSelect={selectEntity}
                grid={grid}
                onToggleGrid={() => setGrid((g) => !g)}
                layers={panelLayers}
                pointerTool={paintTool}
                active={active}
                nav={nav}
              />
            )}
          />
        </main>
        <div style={{ display: "grid", gridAutoRows: "minmax(0, 1fr)", minHeight: 0 }}>
          {shown.Inspector && (
            <section className="cn-dock" aria-label="Inspector dock">
              <DockHeader title="Inspector" icon="inspect" />
              {thinker !== undefined && (
                <WatchLink actor={thinker} onOpenBrain={(path) => open({ kind: "behavior", path })} />
              )}
              <Inspector session={session} entity={selected} file={file} />
              {file === undefined && (
                <>
                  <FracturePanel session={session} selected={selected} onLayers={setFractureLayers} />
                  <GarmentPaint session={session} selected={selected} onTool={setPaintTool} />
                </>
              )}
            </section>
          )}
          {shown["Agent Activity"] && (
            <section className="cn-dock" aria-label="Agent Activity dock">
              <DockHeader title="Agent Activity" icon="agent">
                <IconButton
                  icon="popout"
                  label="Open Agent Activity as a tab"
                  onClick={() => open({ kind: "activity" })}
                />
              </DockHeader>
              <Activity session={session} onSelect={selectEntity} studio={studio} />
            </section>
          )}
          <TeamDesk
            session={session}
            team={team}
            shown={shown["Team Questions"]}
            onReveal={revealQuestions}
            onOpenTab={() => open({ kind: "questions" })}
          />
        </div>
        {bottomTab !== undefined && (
          <footer
            className="cn-dock"
            style={{
              gridColumn: "1 / 4",
              borderTop: "1px solid var(--c-rim)",
              display: "flex",
              flexDirection: "column",
            }}
            aria-label="Bottom panel"
          >
            <Tabs
              label="Bottom panel"
              tabs={bottomTabs.map((d) => ({ id: d, label: d, icon: BOTTOM[d] }))}
              active={bottomTab}
              onActivate={(id) => setBottom(id as BottomTab)}
            />
            <div style={{ flex: 1, minHeight: 0, overflow: "auto" }}>
              {bottomTab === "Output" && (
                <section aria-label="Output panel">
                  <Output session={session} />
                </section>
              )}
              {bottomTab === "Network" && <NetworkPanel playtest={playtest} />}
              {bottomTab === "Studio" && (
                <StudioPanel session={session} studio={studio} onOpenBoard={() => open({ kind: "board" })} />
              )}
            </div>
          </footer>
        )}
        <StatusBar session={session} />
        {scene.dialogs}
        {codeGuard.dialog}
        {projectMenu.overlay}
        {fileMenu.dialog}
        {newAiFile.dialog}
        {dialog === "settings" && (
          <EditorSettings
            nav={nav}
            onChange={setNav}
            code={codeSettings}
            onCodeChange={setCodeSettings}
            onClose={() => setDialog(undefined)}
          />
        )}
        {dialog === "controls" && <ViewportControls onClose={() => setDialog(undefined)} />}
        {dialog === "codeKeys" && <CodeKeys onClose={() => setDialog(undefined)} />}
      </div>
    </CueContext.Provider>
  );
}
