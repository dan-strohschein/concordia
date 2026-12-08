// The workspace's tab model (ADR-0381; M18 18.3): the scene first, editors beside it.
import {
  activateTab,
  closeTab,
  INITIAL,
  moveTab,
  neighbourScene,
  openTab,
  sceneClosed,
  sceneSaved,
  sceneShown,
  sceneToOpen,
  tabId,
} from "../../src/workspace/tabs";

const graph = (path: string) => ({ kind: "graph" as const, path });

test("the_workspace_starts_with_the_scene", () => {
  expect(INITIAL.tabs).toEqual([{ kind: "scene" }]);
  expect(INITIAL.active).toBe("scene");
});

test("opening_a_tab_activates_it", () => {
  const w = openTab(INITIAL, graph("graphs/enemy.graph.ron"));
  expect(w.tabs.map(tabId)).toEqual(["scene", "graph:graphs/enemy.graph.ron"]);
  expect(w.active).toBe("graph:graphs/enemy.graph.ron");
});

test("opening_the_same_graph_twice_focuses_one_tab", () => {
  let w = openTab(INITIAL, graph("a.graph.ron"));
  w = openTab(w, { kind: "board" });
  w = openTab(w, graph("a.graph.ron"));
  expect(w.tabs.map(tabId)).toEqual(["scene", "graph:a.graph.ron", "board"]);
  expect(w.active).toBe("graph:a.graph.ron");
  expect(openTab(w, { kind: "board" }).tabs).toHaveLength(3);
});

test("only_graph_files_open_as_graph_tabs", () => {
  expect(openTab(INITIAL, graph("scenes/main.scene.ron"))).toBe(INITIAL);
  expect(openTab(INITIAL, graph(""))).toBe(INITIAL);
});

test("the_scene_tab_cannot_close", () => {
  expect(closeTab(INITIAL, "scene")).toBe(INITIAL);
});

test("closing_the_active_tab_activates_its_left_neighbour", () => {
  let w = openTab(INITIAL, graph("a.graph.ron"));
  w = openTab(w, graph("b.graph.ron"));
  w = closeTab(w, "graph:b.graph.ron");
  expect(w.active).toBe("graph:a.graph.ron");
  w = closeTab(w, "graph:a.graph.ron");
  expect(w.active).toBe("scene");
  expect(w.tabs).toEqual([{ kind: "scene" }]);
});

test("closing_another_tab_keeps_the_active_one", () => {
  let w = openTab(INITIAL, graph("a.graph.ron"));
  w = openTab(w, { kind: "board" });
  w = closeTab(w, "graph:a.graph.ron");
  expect(w.active).toBe("board");
});

test("activating_an_unknown_tab_changes_nothing", () => {
  expect(activateTab(INITIAL, "board")).toBe(INITIAL);
  const w = openTab(INITIAL, { kind: "board" });
  expect(activateTab(w, "scene").active).toBe("scene");
});

test("reorder_keeps_the_scene_first", () => {
  let w = openTab(INITIAL, graph("a.graph.ron"));
  w = openTab(w, { kind: "board" });
  expect(moveTab(w, "board", 1).tabs.map(tabId)).toEqual(["scene", "board", "graph:a.graph.ron"]);
  expect(moveTab(w, "board", 0).tabs.map(tabId)).toEqual(["scene", "board", "graph:a.graph.ron"]);
  expect(moveTab(w, "scene", 2)).toBe(w);
  expect(moveTab(w, "board", 99).tabs.map(tabId)).toEqual(["scene", "graph:a.graph.ron", "board"]);
});

// M18 18.8, at the author's request: Agent Activity and Team Questions open as full-size tabs.
test("activity_and_questions_open_as_one_tab_each", () => {
  let w = openTab(INITIAL, { kind: "activity" });
  w = openTab(w, { kind: "questions" });
  w = openTab(w, { kind: "activity" });
  expect(w.tabs.map(tabId)).toEqual(["scene", "activity", "questions"]);
  expect(w.active).toBe("activity");
  expect(closeTab(w, "questions").tabs.map(tabId)).toEqual(["scene", "activity"]);
});

// One tab per scene (2026-12-07, at the author's request): the engine holds one scene at a time,
// so scene tabs follow its `scene` events and a click on another scene's tab opens that scene.
const sceneTab = (path: string) => ({ kind: "scene" as const, path });

test("the_first_scene_opened_names_the_placeholder_tab", () => {
  const w = sceneShown(INITIAL, "scenes/town.scene.ron");
  expect(w.tabs).toEqual([sceneTab("scenes/town.scene.ron")]);
  expect(w.active).toBe("scene:scenes/town.scene.ron");
  expect(w.scene).toBe("scenes/town.scene.ron");
});

test("opening_another_scene_adds_its_tab_after_the_scenes_and_shows_it", () => {
  let w = openTab(sceneShown(INITIAL, "scenes/town.scene.ron"), graph("a.graph.ron"));
  w = sceneShown(w, "scenes/harbour_watch.scene.ron");
  expect(w.tabs.map(tabId)).toEqual([
    "scene:scenes/town.scene.ron",
    "scene:scenes/harbour_watch.scene.ron",
    "graph:a.graph.ron",
  ]);
  expect(w.active).toBe("scene:scenes/harbour_watch.scene.ron");
  expect(w.scene).toBe("scenes/harbour_watch.scene.ron");
});

test("reopening_a_scene_with_a_tab_shows_that_tab", () => {
  let w = sceneShown(sceneShown(INITIAL, "scenes/a.scene.ron"), "scenes/b.scene.ron");
  w = sceneShown(w, "scenes/a.scene.ron");
  expect(w.tabs).toHaveLength(2);
  expect(w.active).toBe("scene:scenes/a.scene.ron");
  expect(w.scene).toBe("scenes/a.scene.ron");
});

test("save_as_renames_the_current_scenes_tab", () => {
  let w = sceneShown(sceneShown(INITIAL, "scenes/a.scene.ron"), "scenes/b.scene.ron");
  w = sceneSaved(w, "scenes/b_copy.scene.ron");
  expect(w.tabs.map(tabId)).toEqual(["scene:scenes/a.scene.ron", "scene:scenes/b_copy.scene.ron"]);
  expect(w.active).toBe("scene:scenes/b_copy.scene.ron");
  expect(w.scene).toBe("scenes/b_copy.scene.ron");
  // Saving over another open scene's file leaves one tab for it.
  expect(sceneSaved(w, "scenes/a.scene.ron").tabs.map(tabId)).toEqual(["scene:scenes/a.scene.ron"]);
  expect(sceneSaved(w, "scenes/b_copy.scene.ron")).toBe(w);
});

test("a_click_on_another_scenes_tab_asks_to_open_that_scene", () => {
  const w = sceneShown(sceneShown(INITIAL, "scenes/a.scene.ron"), "scenes/b.scene.ron");
  expect(sceneToOpen(w, "scene:scenes/a.scene.ron")).toBe("scenes/a.scene.ron");
  expect(sceneToOpen(w, "scene:scenes/b.scene.ron")).toBeUndefined();
  expect(sceneToOpen(openTab(w, { kind: "board" }), "board")).toBeUndefined();
});

test("the_open_scenes_tab_closes_only_after_switching_and_the_last_never", () => {
  const one = sceneShown(INITIAL, "scenes/a.scene.ron");
  expect(closeTab(one, "scene:scenes/a.scene.ron")).toBe(one);
  expect(neighbourScene(one, "scene:scenes/a.scene.ron")).toBeUndefined();
  const two = sceneShown(one, "scenes/b.scene.ron");
  expect(closeTab(two, "scene:scenes/b.scene.ron")).toBe(two);
  expect(neighbourScene(two, "scene:scenes/b.scene.ron")).toBe("scenes/a.scene.ron");
  const back = sceneShown(two, "scenes/a.scene.ron");
  const closed = closeTab(back, "scene:scenes/b.scene.ron");
  expect(closed.tabs.map(tabId)).toEqual(["scene:scenes/a.scene.ron"]);
  expect(closed.active).toBe("scene:scenes/a.scene.ron");
});

// Close Scene (ADR-0382; M18 18.11): the engine closes its scene, and its tab goes.
test("a_closed_scenes_tab_goes_and_its_neighbour_shows", () => {
  let w = sceneShown(sceneShown(INITIAL, "scenes/a.scene.ron"), "scenes/b.scene.ron");
  w = openTab(w, { kind: "board" });
  w = sceneShown(w, "scenes/b.scene.ron");
  const closed = sceneClosed(w, "scenes/b.scene.ron");
  expect(closed.tabs.map(tabId)).toEqual(["scene:scenes/a.scene.ron", "board"]);
  expect(closed.active).toBe("scene:scenes/a.scene.ron");
  expect(closed.scene).toBeUndefined();
});

test("closing_the_last_scene_leaves_the_no_scene_tab", () => {
  const w = openTab(sceneShown(INITIAL, "scenes/a.scene.ron"), { kind: "board" });
  const closed = sceneClosed(w, "scenes/a.scene.ron");
  expect(closed.tabs.map(tabId)).toEqual(["scene", "board"]);
  expect(closed.active).toBe("board");
  expect(closed.scene).toBeUndefined();
  expect(sceneClosed(INITIAL, "scenes/x.scene.ron")).toBe(INITIAL);
});
