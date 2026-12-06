// Agent presence on workspace tabs (ADR-0381; M18 18.3): a tab shows the dot while an agent works in it.
import {
  agentEntities,
  boardBusy,
  editsScene,
  isAgentEdit,
  markPresence,
  PRESENCE_MS,
  present,
} from "../../src/workspace/presence";

test("an_agent_edit_marks_presence_for_a_while", () => {
  const seen = markPresence({}, "scene", 1000);
  expect(present(seen, "scene", 1000)).toBe(true);
  expect(present(seen, "scene", 1000 + PRESENCE_MS - 1)).toBe(true);
  expect(present(seen, "scene", 1000 + PRESENCE_MS)).toBe(false);
  expect(present(seen, "board", 1000)).toBe(false);
});

test("only_agent_edit_events_count", () => {
  expect(isAgentEdit({ topic: "edit", actor: "agent:level-designer" })).toBe(true);
  expect(isAgentEdit({ topic: "edit", actor: "human:local" })).toBe(false);
  expect(isAgentEdit({ topic: "edit" })).toBe(false);
  expect(isAgentEdit({ topic: "scene", actor: "agent:x" })).toBe(false);
  expect(isAgentEdit({ topic: "edit", actor: 7 })).toBe(false);
});

test("the_board_is_busy_while_an_agent_works_a_task", () => {
  expect(boardBusy([{ status: "in_progress", assignee: "agent:artist" }])).toBe(true);
  expect(boardBusy([{ status: "in_progress", assignee: "human:local" }])).toBe(false);
  expect(boardBusy([{ status: "ready", assignee: "agent:artist" }])).toBe(false);
  expect(boardBusy([{ status: "in_progress", assignee: null }])).toBe(false);
  expect(boardBusy([])).toBe(false);
});

test("an_edit_that_touches_entities_is_a_scene_edit", () => {
  expect(editsScene({ topic: "edit", entities: ["e1"] })).toBe(true);
  expect(editsScene({ topic: "edit", entities: [] })).toBe(false);
  expect(editsScene({ topic: "edit" })).toBe(false);
  expect(editsScene({ topic: "edit", entities: "e1" })).toBe(false);
});

test("only_an_agents_edit_names_entities_for_the_dots", () => {
  expect(agentEntities({ topic: "edit", actor: "agent:artist#1", entities: ["e1", 7, "e2"] })).toEqual(["e1", "e2"]);
  expect(agentEntities({ topic: "edit", actor: "human:local", entities: ["e1"] })).toEqual([]);
  expect(agentEntities({ topic: "edit", actor: "agent:artist#1" })).toEqual([]);
});
