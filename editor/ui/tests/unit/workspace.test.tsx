// The tabbed workspace (ADR-0381; M18 18.3): the viewport hides with its tab and stops drawing.
import { DEFAULT_CODE } from "../../src/code/codeSettings";
import { CodeDocuments } from "../../src/code/documents";
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { EDITOR_VIEW_HISTORY, Viewport } from "../../src/viewport/Viewport";
import { Workspace } from "../../src/workspace/Workspace";
import { WorkspaceTabs } from "../../src/workspace/WorkspaceTabs";
import { PRESENCE_MS } from "../../src/workspace/presence";
import { INITIAL, openTab, sceneShown, type Workspace as State } from "../../src/workspace/tabs";
import { usePresence } from "../../src/workspace/usePresence";
import { useSceneTabs } from "../../src/workspace/useSceneTabs";
import { sceneDockTitle, useProjectName } from "../../src/shell/project";
import { FakeEngine } from "./support/engine";

const invoke = vi.fn<(command: string, args?: unknown) => Promise<void>>(() => Promise.resolve());
vi.mock("@tauri-apps/api/core", () => ({ invoke: (c: string, a?: unknown) => invoke(c, a) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;

const VIEW = { eye: [0, 2, 5], target: [0, 0, 0], projection: { Perspective: { fov_y: 1, near: 0.1, far: 100 } } };

function engine() {
  return new FakeEngine({
    "session.open": () => ({}),
    "events.subscribe": () => ({}),
    "viewport.navigate": () => ({ view: VIEW }),
    "viewport.overlays": () => ({ layers: [] }),
    "viewport.present": () => ({}),
    "capture.screenshot": () => ({ image: { mime_type: "image/png", data_base64: "AA==" } }),
  });
}

async function mount(active: boolean, e = engine()) {
  const session = await EditorSession.open(new EngineClient(e));
  const props = { session, world: "edit" as const, selected: undefined, onSelect: () => {}, grid: true };
  const view = render(<Viewport {...props} onToggleGrid={() => {}} active={active} />);
  const rerender = (a: boolean) => view.rerender(<Viewport {...props} onToggleGrid={() => {}} active={a} />);
  return { engine: e, rerender };
}

afterEach(() => {
  delete window.__CONCORDIA_NATIVE__;
  invoke.mockClear();
});

test("switching_away_from_the_scene_stops_drawing_and_switching_back_draws_again", async () => {
  const { engine: e, rerender } = await mount(true);
  await waitFor(() => expect(e.called("capture.screenshot").length).toBeGreaterThan(0));
  rerender(false);
  const before = e.called("capture.screenshot").length;
  await act(async () => {
    e.event({ topic: "edit", actor: "agent:x", entities: ["e1"] });
    await Promise.resolve();
  });
  expect(e.called("capture.screenshot").length).toBe(before);
  rerender(true);
  await waitFor(() => expect(e.called("capture.screenshot").length).toBeGreaterThan(before));
});

test("switching_away_from_the_scene_hides_the_native_view_and_stops_presenting", async () => {
  window.__CONCORDIA_NATIVE__ = true;
  const { engine: e, rerender } = await mount(true);
  await waitFor(() => expect(e.called("viewport.present").length).toBeGreaterThan(0));
  rerender(false);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("slot_visible", { visible: false }));
  const before = e.called("viewport.present").length;
  await act(async () => {
    e.event({ topic: "edit", actor: "agent:x", entities: ["e1"] });
    await Promise.resolve();
  });
  expect(e.called("viewport.present").length).toBe(before);
  rerender(true);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("slot_visible", { visible: true }));
});

test("the_tab_strip_shows_names_presence_and_closes_editors", () => {
  const close = vi.fn();
  const activate = vi.fn();
  let w = openTab(INITIAL, { kind: "graph", path: "graphs/rockslide.graph.ron" });
  w = openTab(w, { kind: "board" });
  render(
    <WorkspaceTabs
      workspace={w}
      sceneName="quarry_ridge"
      agents={new Set(["graph:graphs/rockslide.graph.ron"])}
      onActivate={activate}
      onClose={close}
    />,
  );
  expect(screen.getByRole("tab", { name: "quarry_ridge" })).toBeTruthy();
  const graphTab = screen.getByRole("tab", { name: "rockslide.graph" });
  expect(graphTab.querySelector("[data-presence]")).not.toBeNull();
  expect(screen.getByRole("tab", { name: "Task board" }).getAttribute("aria-selected")).toBe("true");
  expect(screen.queryByRole("button", { name: "Close quarry_ridge" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Close rockslide.graph" }));
  expect(close).toHaveBeenCalledWith("graph:graphs/rockslide.graph.ron");
  fireEvent.click(graphTab);
  expect(activate).toHaveBeenCalledWith("graph:graphs/rockslide.graph.ron");
});

test("an_agent_edit_marks_its_documents_tab", async () => {
  const e = engine();
  const session = await EditorSession.open(new EngineClient(e));
  const tasks = [{ status: "in_progress", assignee: "agent:artist" }];
  const { result } = renderHook(() => usePresence(session, tasks));
  expect(result.current.agents.has("board")).toBe(true);
  expect(result.current.agents.has("scene")).toBe(false);
  // A human's edit leaves the scene tab alone; an agent's lights it.
  await act(async () => {
    e.event({ topic: "edit", actor: "human:local", entities: ["e1"] });
    await Promise.resolve();
  });
  expect(result.current.agents.has("scene")).toBe(false);
  await act(async () => {
    e.event({ topic: "edit", actor: "agent:level-designer", entities: ["e1"] });
    await Promise.resolve();
  });
  expect(result.current.agents.has("scene")).toBe(true);
  // A graph panel reports its own agent edits.
  act(() => result.current.mark("graph:graphs/rockslide.graph.ron"));
  expect(result.current.agents.has("graph:graphs/rockslide.graph.ron")).toBe(true);
});

test("presence_fades_after_the_agent_stops", async () => {
  vi.useFakeTimers();
  try {
    const session = await EditorSession.open(new EngineClient(engine()));
    const { result } = renderHook(() => usePresence(session, []));
    act(() => result.current.mark("scene"));
    expect(result.current.agents.has("scene")).toBe(true);
    act(() => vi.advanceTimersByTime(PRESENCE_MS + 10));
    expect(result.current.agents.has("scene")).toBe(false);
  } finally {
    vi.useRealTimers();
  }
});

test("the_plus_menu_opens_editors_and_tabs_reorder", () => {
  const openBoard = vi.fn();
  const move = vi.fn();
  const w = openTab(openTab(INITIAL, { kind: "graph", path: "a.graph.ron" }), { kind: "board" });
  render(
    <WorkspaceTabs
      workspace={w}
      sceneName="quarry_ridge"
      agents={new Set()}
      onActivate={() => {}}
      onClose={() => {}}
      onMove={move}
      openable={[{ label: "Task board", run: openBoard }]}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Open an editor" }));
  fireEvent.click(screen.getByRole("menuitem", { name: /Task board/ }));
  expect(openBoard).toHaveBeenCalledOnce();
  expect(screen.queryByRole("menu")).toBeNull();
  fireEvent.keyDown(screen.getByRole("tab", { name: "Task board" }), {
    key: "ArrowLeft",
    ctrlKey: true,
    shiftKey: true,
  });
  expect(move).toHaveBeenCalledWith("board", 1);
});

// M18 18.8: the agent docks open as full-size tabs, named like their docks and closable.
test("agent_dock_tabs_are_named_like_their_docks_and_show_their_panel", async () => {
  const session = await EditorSession.open(new EngineClient(engine()));
  const w = openTab(openTab(INITIAL, { kind: "questions" }), { kind: "activity" });
  render(
    <Workspace
      session={session}
      workspace={w}
      onChange={() => {}}
      onSwitchScene={() => Promise.resolve(true)}
      sceneName="quarry_ridge"
      studio={{ teamMode: true, roles: [], tasks: [] } as never}
      agents={new Set()}
      mark={() => {}}
      scene={() => <p>scene</p>}
      panel={(kind) => <p>{`${kind} panel`}</p>}
      openable={[]}
      code={new CodeDocuments()}
      codeSettings={DEFAULT_CODE}
    />,
  );
  expect(screen.getByRole("tab", { name: "Agent Activity" }).getAttribute("aria-selected")).toBe("true");
  expect(screen.getByRole("button", { name: "Close Team Questions" })).toBeTruthy();
  expect(screen.getByText("activity panel")).toBeTruthy();
  expect(screen.queryByText("questions panel")).toBeNull();
});

// M18 18.9: editor tabs are panels too, so their native controls take the theme's look.
test("graph_and_board_tabs_are_themed_panels", async () => {
  const session = await EditorSession.open(new EngineClient(engine()));
  const w = openTab(openTab(INITIAL, { kind: "graph", path: "a.graph.ron" }), { kind: "board" });
  render(
    <Workspace
      session={session}
      workspace={w}
      onChange={() => {}}
      onSwitchScene={() => Promise.resolve(true)}
      sceneName="s"
      studio={{ teamMode: true, roles: [], tasks: [] } as never}
      agents={new Set()}
      mark={() => {}}
      scene={() => null}
      panel={() => null}
      openable={[]}
      code={new CodeDocuments()}
      codeSettings={DEFAULT_CODE}
    />,
  );
  // The graph tab is hidden (the board shows), so it isn't a region to queries: find it by label.
  expect(document.querySelector("section[aria-label='Graph panel']")?.classList.contains("cn-dock")).toBe(true);
  expect(screen.getByRole("region", { name: "Task board" }).closest(".cn-dock")).not.toBeNull();
});

// The browser stream continues its own view's temporal history: one frame building on the last
// (~60 ms) instead of settling a fresh jitter cycle per picture (~470 ms; 2026-12-06).
test("the_streamed_picture_continues_the_editor_views_history", async () => {
  const { engine: e } = await mount(true);
  await waitFor(() => expect(e.called("capture.screenshot").length).toBeGreaterThan(0));
  for (const params of e.called("capture.screenshot")) {
    expect(params.history).toEqual(expect.any(Number));
    expect(params.history).toBe(EDITOR_VIEW_HISTORY);
    expect(params.temporal_frames).toBeUndefined();
  }
});

// The window is transparent (the native viewport draws beneath the page), so the strip needs its
// own ground or the desktop shows through it (2026-12-07).
test("the_tab_strip_has_its_own_background", () => {
  render(
    <WorkspaceTabs
      workspace={INITIAL}
      sceneName="s"
      agents={new Set()}
      onActivate={() => {}}
      onClose={() => {}}
      openable={[{ label: "Task board", run: () => {} }]}
    />,
  );
  const strip = screen.getByRole("tablist", { name: "Workspace" }).parentElement as HTMLElement;
  expect(strip.style.background).toBe("var(--c-void)");
  expect(strip.contains(screen.getByRole("button", { name: "Open an editor" }))).toBe(true);
});

// One tab per scene (2026-12-07): the tabs share the one viewport, and another scene's tab opens it.
function twoScenes() {
  return sceneShown(sceneShown(INITIAL, "scenes/town.scene.ron"), "scenes/harbour_watch.scene.ron");
}

async function mountScenes(w: State, switchScene = vi.fn(() => Promise.resolve(true))) {
  const session = await EditorSession.open(new EngineClient(engine()));
  const change = vi.fn<(next: State | ((w: State) => State)) => void>();
  const scene = vi.fn((active: boolean) => <p>{`viewport ${active ? "shown" : "hidden"}`}</p>);
  render(
    <Workspace
      session={session}
      workspace={w}
      onChange={change}
      onSwitchScene={switchScene}
      sceneName="Town"
      studio={{ teamMode: false, roles: [], tasks: [] } as never}
      agents={new Set(["scene"])}
      mark={() => {}}
      scene={scene}
      panel={() => null}
      openable={[]}
      code={new CodeDocuments()}
      codeSettings={DEFAULT_CODE}
    />,
  );
  return { change, switchScene, scene };
}

test("scene_tabs_are_named_by_file_and_share_one_viewport", async () => {
  const { scene } = await mountScenes(twoScenes());
  expect(screen.getByRole("tab", { name: "town" })).toBeTruthy();
  const current = screen.getByRole("tab", { name: "harbour_watch" });
  expect(current.getAttribute("aria-selected")).toBe("true");
  expect(current.querySelector("[data-presence]")).not.toBeNull();
  expect(screen.getAllByText("viewport shown")).toHaveLength(1);
  expect(new Set(scene.mock.calls.map(([active]) => active))).toEqual(new Set([true]));
});

test("clicking_another_scenes_tab_opens_that_scene", async () => {
  const { change, switchScene } = await mountScenes(twoScenes());
  fireEvent.click(screen.getByRole("tab", { name: "town" }));
  expect(switchScene).toHaveBeenCalledWith("scenes/town.scene.ron");
  expect(change).not.toHaveBeenCalled();
});

test("closing_the_open_scenes_tab_switches_to_its_neighbour_then_closes_it", async () => {
  const { change, switchScene } = await mountScenes(twoScenes());
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Close harbour_watch" }));
    await Promise.resolve();
  });
  expect(switchScene).toHaveBeenCalledWith("scenes/town.scene.ron");
  const update = change.mock.calls.at(-1)?.[0];
  if (typeof update !== "function") throw new Error("closes with an update of the latest workspace");
  // The engine's answer can arrive before its `opened` event: the close still goes through.
  const after = update(twoScenes());
  expect(after.tabs).toEqual([{ kind: "scene", path: "scenes/town.scene.ron" }]);
});

test("a_cancelled_switch_keeps_the_scene_tab", async () => {
  const { change } = await mountScenes(
    twoScenes(),
    vi.fn(() => Promise.resolve(false)),
  );
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Close harbour_watch" }));
    await Promise.resolve();
  });
  expect(change).not.toHaveBeenCalled();
});

// Close Scene (M18 18.11): the last scene's tab closes the scene itself.
test("closing_the_only_scene_tab_closes_the_scene", async () => {
  const closeScene = vi.fn();
  const session = await EditorSession.open(new EngineClient(engine()));
  render(
    <Workspace
      session={session}
      workspace={sceneShown(INITIAL, "scenes/town.scene.ron")}
      onChange={() => {}}
      onSwitchScene={() => Promise.resolve(true)}
      onCloseScene={closeScene}
      sceneName="Town"
      studio={{ teamMode: false, roles: [], tasks: [] } as never}
      agents={new Set()}
      mark={() => {}}
      scene={() => null}
      panel={() => null}
      openable={[]}
      code={new CodeDocuments()}
      codeSettings={DEFAULT_CODE}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Close town" }));
  expect(closeScene).toHaveBeenCalledOnce();
});

test("an_editor_opened_before_the_scene_is_known_stays_in_front", async () => {
  const town = "scenes/town.scene.ron";
  const e = new FakeEngine({
    ...engine().handlers,
    "scene.info": () => ({ name: "Town", path: town, dirty: false }),
  });
  const session = await EditorSession.open(new EngineClient(e));
  const { result } = renderHook(() => useSceneTabs(session));
  // The answer about the scene is still on its way.
  act(() => result.current[1]((w) => openTab(w, { kind: "graph", path: "graphs/lava.graph.ron" })));
  await waitFor(() => expect(result.current[0].scene).toBe(town));
  expect(result.current[0].active).toBe("graph:graphs/lava.graph.ron");
  expect(result.current[0].tabs[0]).toEqual({ kind: "scene", path: town });
});

test("a_closed_scene_reopens_its_neighbours_tab", async () => {
  const e = new FakeEngine({
    ...engine().handlers,
    "scene.info": () => ({ name: "Town", path: "scenes/town.scene.ron", dirty: false }),
  });
  const session = await EditorSession.open(new EngineClient(e));
  const reopen = vi.fn();
  const { result } = renderHook(() => useSceneTabs(session, reopen));
  await waitFor(() => expect(result.current[0].scene).toBe("scenes/town.scene.ron"));
  await act(async () => {
    e.event({ topic: "scene", event: "opened", path: "scenes/harbour_watch.scene.ron" });
    await Promise.resolve();
  });
  await act(async () => {
    e.event({ topic: "scene", event: "closed", path: "scenes/harbour_watch.scene.ron" });
    await Promise.resolve();
  });
  expect(result.current[0].active).toBe("scene:scenes/town.scene.ron");
  expect(reopen).toHaveBeenCalledWith("scenes/town.scene.ron");
  await act(async () => {
    e.event({ topic: "scene", event: "opened", path: "scenes/town.scene.ron" });
    e.event({ topic: "scene", event: "closed", path: "scenes/town.scene.ron" });
    await Promise.resolve();
  });
  expect(result.current[0].active).toBe("scene");
  expect(reopen).toHaveBeenCalledTimes(1);
});

// The Scene dock names the open project (ADR-0382): "Scene :: <project>".
test("the_scene_dock_names_the_project", async () => {
  const e = new FakeEngine({ ...engine().handlers, "project.info": () => ({ name: "Lamplight", root: "/p" }) });
  const session = await EditorSession.open(new EngineClient(e));
  const { result } = renderHook(() => useProjectName(session));
  await waitFor(() => expect(result.current).toBe("Lamplight"));
  expect(sceneDockTitle("Lamplight")).toBe("Scene :: Lamplight");
  expect(sceneDockTitle(undefined)).toBe("Scene");
});

test("scene_tabs_follow_the_engines_scene_events", async () => {
  const e = new FakeEngine({
    ...engine().handlers,
    "scene.info": () => ({ name: "Town", path: "scenes/town.scene.ron", dirty: false }),
  });
  const session = await EditorSession.open(new EngineClient(e));
  const { result } = renderHook(() => useSceneTabs(session));
  await waitFor(() => expect(result.current[0].scene).toBe("scenes/town.scene.ron"));
  await act(async () => {
    e.event({ topic: "scene", event: "opened", path: "scenes/harbour_watch.scene.ron" });
    await Promise.resolve();
  });
  expect(result.current[0].active).toBe("scene:scenes/harbour_watch.scene.ron");
  await act(async () => {
    e.event({ topic: "scene", event: "saved", path: "scenes/harbour_copy.scene.ron" });
    e.event({ topic: "scene", event: "new", path: "scenes/fresh.scene.ron" });
    await Promise.resolve();
  });
  expect(result.current[0].tabs.map((t) => ("path" in t ? t.path : t.kind))).toEqual([
    "scenes/town.scene.ron",
    "scenes/harbour_copy.scene.ron",
    "scenes/fresh.scene.ron",
  ]);
  expect(result.current[0].active).toBe("scene:scenes/fresh.scene.ron");
});
