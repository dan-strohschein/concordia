// The workspace's tab model (ADR-0381; M18 18.3): the scene first, editors beside it.
import { activateTab, closeTab, INITIAL, moveTab, openTab, tabId } from "../../src/workspace/tabs";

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
