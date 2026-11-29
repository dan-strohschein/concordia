// The editor window, laid out like Godot 4 (docs/design/editor-ux.md): menu bar with run controls,
// Scene + FileSystem docks on the left, the viewport in the center, the Inspector on the right and
// the Output panel at the bottom, plus the Agent Activity dock under the Inspector. Under the
// Inspector, the Fracture panel shows for a selected mesh and Garment paint for a wearer. In Agent Studio
// projects the bottom panel also has a Studio tab (ADR-0083). Shortcuts follow Godot.
import { useCallback, useEffect, useMemo, useState } from "react";

import { Activity } from "../activity/Activity";
import { EDITOR_ACTOR, type EditorSession } from "../engine/session";
import { FileSystem } from "../files/FileSystem";
import { FracturePanel } from "../fracture/FracturePanel";
import { PAINT_LAYER } from "../garment/brush";
import { GarmentPaint } from "../garment/GarmentPaint";
import type { PaintBrush } from "../garment/stroke";
import { Inspector } from "../inspector/Inspector";
import { Outliner } from "../outliner/Outliner";
import { EscalationBadge, TeamDesk } from "../questions/TeamQuestions";
import { useTeamQuestions } from "../questions/questions";
import { GraphPanel } from "../graph/GraphPanel";
import { Output } from "../output/Output";
import { StudioPanel } from "../studio/StudioPanel";
import { agentRole, roleColors, useStudio } from "../studio/studio";
import { isNative } from "../viewport/native";
import { Viewport } from "../viewport/Viewport";
import { ALL_DOCKS, DOCKS, TEAM_DOCKS, visibleDocks, windowGrid, type DockSet } from "./docks";
import { MenuBar, type Menu } from "./MenuBar";
import { useSceneMenu } from "./useSceneMenu";

const dock: React.CSSProperties = { background: "#232323", overflow: "auto", minHeight: 0 };
const title: React.CSSProperties = { padding: "3px 8px", background: "#2d2d2d", fontWeight: 600 };

export function Editor({ session }: { session: EditorSession }) {
  const [selected, setSelected] = useState<string>();
  // A material picked in the FileSystem dock; selecting an entity shows the entity again.
  const [material, setMaterial] = useState<string>();
  const selectEntity = useCallback((id: string | undefined) => {
    setMaterial(undefined);
    setSelected(id);
  }, []);
  const [world, setWorld] = useState<"edit" | "play">("edit");
  const scene = useSceneMenu(session);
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
  const [bottom, setBottom] = useState<"Output" | "Graph" | "Studio">("Studio");
  const [graphPath, setGraphPath] = useState<string>();
  const openGraph = useCallback((path: string) => {
    setGraphPath(path);
    setBottom("Graph");
  }, []);
  const revealQuestions = useCallback(() => setShown((s) => ({ ...s, "Team Questions": true })), []);
  const visible = visibleDocks(shown, teamMode);

  const bottomTabs = (["Output", "Graph", "Studio"] as const).filter((d) => visible[d]);
  const bottomTab = bottomTabs.includes(bottom) ? bottom : bottomTabs[0];
  const layout = windowGrid(visible, bottomTab === "Graph");
  const act = (method: string, params: Record<string, unknown> = {}) =>
    void session.call(method, { ...params, actor: EDITOR_ACTOR });
  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (!mod || e.target instanceof HTMLInputElement) return;
      if (e.key.toLowerCase() === "z") {
        e.preventDefault();
        act(e.shiftKey ? "txn.redo" : "txn.undo");
      }
    };
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  });
  const editMenu: Menu = {
    label: "Edit",
    items: [
      { label: "Undo", shortcut: "⌘Z", run: () => act("txn.undo") },
      { label: "Redo", shortcut: "⇧⌘Z", run: () => act("txn.redo") },
    ],
  };
  const viewMenu: Menu = {
    label: "View",
    items: [
      ...DOCKS.filter((d) => teamMode || !TEAM_DOCKS.includes(d)).map((d) => ({
        label: d,
        checked: shown[d],
        run: () => setShown((s) => ({ ...s, [d]: !s[d] })),
      })),
      "separator",
      { label: "Grid", checked: grid, run: () => setGrid((g) => !g) },
    ],
  };
  const run = (method: string, next: "edit" | "play", params: Record<string, unknown> = {}) => {
    void session.call(method, params).then(() => setWorld(next));
  };
  return (
    <div
      style={{
        display: "grid",
        gridTemplateRows: layout.rows,
        gridTemplateColumns: layout.columns,
        height: "100vh",
        background: isNative() ? "transparent" : "#1b1b1b",
        color: "#ddd",
        font: "13px system-ui",
      }}
    >
      <header
        style={{
          gridColumn: "1 / 4",
          display: "flex",
          alignItems: "center",
          gap: 12,
          padding: "0 8px",
          background: "#2a2a2a",
        }}
      >
        <MenuBar
          menus={[
            scene.menu,
            editMenu,
            viewMenu,
            ...["Project", "Debug", "Editor", "Help"].map((label) => ({ label, items: [] })),
          ]}
        />
        <span style={{ flex: 1, textAlign: "center", fontWeight: 600 }}>
          3D
          <EscalationBadge team={team} />
        </span>
        {scene.error !== undefined && (
          <span role="alert" style={{ color: "#e88", maxWidth: 400, overflow: "hidden", textOverflow: "ellipsis" }}>
            {scene.error}
          </span>
        )}
        <div role="toolbar" aria-label="Run" style={{ display: "flex", gap: 4 }}>
          <button title="Play" onClick={() => run("sim.play", "play")}>
            ▶
          </button>
          <button title="Pause" onClick={() => run("sim.pause", "play")}>
            ⏸
          </button>
          <button title="Step 1 tick" onClick={() => run("sim.step", "play", { ticks: 1 })}>
            ⏭
          </button>
          <button title="Stop" onClick={() => run("sim.stop", "edit")}>
            ■
          </button>
        </div>
      </header>
      <div style={{ display: "grid", gridAutoRows: "minmax(0, 1fr)", minHeight: 0 }}>
        {shown.Scene && (
          <section
            style={{ ...dock, display: "flex", flexDirection: "column", overflow: "hidden" }}
            aria-label="Scene dock"
          >
            <div style={title}>Scene</div>
            <Outliner session={session} selected={selected} onSelect={selectEntity} />
          </section>
        )}
        {shown.FileSystem && (
          <section style={{ ...dock, borderTop: "1px solid #111" }} aria-label="FileSystem dock">
            <div style={title}>FileSystem</div>
            <FileSystem
              session={session}
              onOpenScene={scene.openScene}
              onOpenGraph={openGraph}
              onSelectMaterial={setMaterial}
              selected={material}
            />
          </section>
        )}
      </div>
      <main style={{ minHeight: 0 }}>
        <Viewport
          session={session}
          world={world}
          selected={selected}
          onSelect={selectEntity}
          grid={grid}
          onToggleGrid={() => setGrid((g) => !g)}
          layers={panelLayers}
          pointerTool={paintTool}
        />
      </main>
      <div style={{ display: "grid", gridAutoRows: "minmax(0, 1fr)", minHeight: 0 }}>
        {shown.Inspector && (
          <section style={dock} aria-label="Inspector dock">
            <div style={title}>Inspector</div>
            <Inspector session={session} entity={selected} material={material} />
            {material === undefined && (
              <>
                <FracturePanel session={session} selected={selected} onLayers={setFractureLayers} />
                <GarmentPaint session={session} selected={selected} onTool={setPaintTool} />
              </>
            )}
          </section>
        )}
        {shown["Agent Activity"] && (
          <section style={{ ...dock, borderTop: "1px solid #111" }} aria-label="Agent Activity dock">
            <div style={title}>Agent Activity</div>
            <Activity session={session} onSelect={selectEntity} studio={studio} />
          </section>
        )}
        <TeamDesk session={session} team={team} shown={shown["Team Questions"]} onReveal={revealQuestions} />
      </div>
      {bottomTab !== undefined && (
        <footer
          style={{
            gridColumn: "1 / 4",
            ...dock,
            borderTop: "1px solid #111",
            display: "flex",
            flexDirection: "column",
          }}
          aria-label="Bottom panel"
        >
          <div role="tablist" aria-label="Bottom panel" style={{ ...title, display: "flex", gap: 12 }}>
            {bottomTabs.map((d) => (
              <button
                key={d}
                type="button"
                role="tab"
                aria-selected={d === bottomTab}
                onClick={() => setBottom(d)}
                style={{
                  background: "transparent",
                  border: "none",
                  color: "inherit",
                  font: "inherit",
                  opacity: d === bottomTab ? 1 : 0.55,
                  padding: 0,
                }}
              >
                {d}
              </button>
            ))}
          </div>
          <div style={{ flex: 1, minHeight: 0, overflow: "auto" }}>
            {bottomTab === "Output" && (
              <section aria-label="Output panel">
                <Output session={session} />
              </section>
            )}
            {bottomTab === "Graph" &&
              (graphPath === undefined ? (
                <p style={{ padding: 8, opacity: 0.6 }}>Double-click a .graph.ron in FileSystem to open it here.</p>
              ) : (
                <section aria-label="Graph panel" style={{ height: "100%" }}>
                  <GraphPanel
                    session={session}
                    path={graphPath}
                    roleColor={(actor) => roleColors(studio.roles)[agentRole(actor) ?? ""]}
                  />
                </section>
              ))}
            {bottomTab === "Studio" && <StudioPanel session={session} studio={studio} />}
          </div>
        </footer>
      )}
      {scene.dialogs}
    </div>
  );
}
