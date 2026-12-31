// Editing a brain (M23b 23b.2): each gesture's `graph.apply` edits, applied here as the engine
// does; where a dragged card lands; checked settings; and Apply while play is recorded.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { type Brain, type BrainGraph, type BrainReading, cardsOf } from "../../src/behavior/brain";
import { BrainPanel } from "../../src/behavior/BrainPanel";
import { dropAt } from "../../src/behavior/drop";
import {
  addGuard,
  addStep,
  copyCard,
  freshId,
  moveCard,
  type Outcome,
  pasteCard,
  readValue,
  removeCard,
  removeGuard,
  slotFor,
} from "../../src/behavior/edit";
import { CARD_WIDTH, layout } from "../../src/behavior/layout";
import { paletteOf } from "../../src/behavior/Palette";
import { makeBrain, makeProfile, makeQuery } from "../../src/behavior/useNewAiFile";
import { EditorSession } from "../../src/engine/session";
import type { GraphEdit, Input, Library, NodeDef } from "../../src/graph/model";
import { FakeEngine, oneEntity, RpcFailure } from "./support/engine";

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;
beforeEach(() => vi.stubGlobal("requestAnimationFrame", () => 0));

const def = (op: string, exec_out: string[], inputs: [string, string, boolean][] = []): [string, NodeDef] => [
  `behavior.${op}`,
  {
    op: `behavior.${op}`,
    category: "Behavior",
    docs: `${op} docs`,
    pure: false,
    event: op === "root",
    dynamic: false,
    exec_in: ["in"],
    exec_out,
    inputs: inputs.map(([name, ty, required]) => ({ name, ty, required })),
    outputs: [],
  },
];
const MANY = ["child0", "child1"];
const LIBRARY: Library = Object.fromEntries([
  def("root", ["child"]),
  def("selector", MANY),
  def("sequence", MANY),
  def("random", MANY, [["weights", "String", false]]),
  def("utility", MANY),
  def("option", ["child"], [["name", "String", true]]),
  def("condition", ["child"], [["key", "String", true]]),
  def("cooldown", ["child"], [["seconds", "f32", true]]),
  def("wait", [], [["seconds", "f32", true]]),
  def("dodge", []),
]);
const text = (Text: string): Input => ({ Value: { Text } });

/** Applies edits as `concordia-graph` does: a link that isn't there can't be removed. */
function applied(before: BrainGraph, edits: GraphEdit[]): BrainGraph {
  const g = structuredClone(before);
  const at = (id: string) => {
    const node = g.nodes[id];
    if (node === undefined) throw new Error(`no node ${id}`);
    return node;
  };
  const same = (a: string[], b: string[]) => a.join() === b.join();
  for (const edit of edits) {
    if ("AddNode" in edit) g.nodes[edit.AddNode.id ?? freshId()] = { op: edit.AddNode.op, inputs: {} };
    else if ("RemoveNode" in edit) {
      const { id } = edit.RemoveNode;
      at(id);
      g.nodes = Object.fromEntries(Object.entries(g.nodes).filter(([n]) => n !== id));
      g.exec = g.exec.filter(([a, , b]) => a !== id && b !== id);
    } else if ("ConnectExec" in edit) {
      const { from, from_pin, to, to_pin } = edit.ConnectExec;
      at(from);
      at(to);
      g.exec.push([from, from_pin, to, to_pin]);
    } else if ("DisconnectExec" in edit) {
      const { from, from_pin, to, to_pin } = edit.DisconnectExec;
      const rest = g.exec.filter((l) => !same(l, [from, from_pin, to, to_pin]));
      if (rest.length === g.exec.length) throw new Error(`no link ${from}.${from_pin}`);
      g.exec = rest;
    } else if ("SetValue" in edit) at(edit.SetValue.node).inputs[edit.SetValue.pin] = { Value: edit.SetValue.value };
    else if ("Connect" in edit) {
      const { from, from_pin, to, to_pin } = edit.Connect;
      at(to).inputs[to_pin] = { Link: [from, from_pin] };
    } else if ("SetLabel" in edit) {
      const { node, name = "", note = "" } = edit.SetLabel;
      g.labels = { ...g.labels, [node]: { name, note } };
    } else if ("SetVariable" in edit) g.variables = [...(g.variables ?? []), { ...edit.SetVariable }];
    else throw new Error(`not expected: ${JSON.stringify(edit)}`);
  }
  return g;
}

const cards = (graph: BrainGraph): Brain => cardsOf({ graph, order: [], problems: [] });

/** A brain as text: `selector(wait, cooldown>dodge)`; loose steps come after a `|`. */
function shape(graph: BrainGraph): string {
  const brain = cards(graph);
  const say = (id: string): string => {
    const card = brain.cards[id];
    if (card === undefined) return "?";
    const own = [...card.guards, card.step].map((p) => p.op.replace("behavior.", "")).join(">");
    return card.children.length === 0 ? own : `${own}(${card.children.map(say).join(", ")})`;
  };
  return [brain.root === undefined ? "" : say(brain.root), ...brain.loose.map(say)].join("|");
}
const done = (graph: BrainGraph, outcome: Outcome) => {
  if ("refused" in outcome) throw new Error(outcome.refused);
  return applied(graph, outcome.edits);
};

/** root → pick(random: rest 5, [often] hide 3, both(sequence) 1) */
const brain = (): BrainGraph => ({
  id: "g",
  kind: "Behavior",
  layout: {},
  labels: { hide: { name: "Hide", note: "Behind the crates." } },
  variables: [
    { name: "scared", ty: "bool" },
    { name: "food", ty: "f32" },
  ],
  nodes: {
    root: { op: "behavior.root", inputs: {} },
    pick: { op: "behavior.random", inputs: { weights: text("5, 3, 1") } },
    rest: { op: "behavior.wait", inputs: { seconds: { Value: { Float: 2 } } } },
    often: { op: "behavior.condition", inputs: { key: text("scared") } },
    hide: { op: "behavior.dodge", inputs: {} },
    both: { op: "behavior.sequence", inputs: {} },
  },
  exec: [
    ["root", "child", "pick", "in"],
    ["pick", "child0", "rest", "in"],
    ["pick", "child1", "often", "in"],
    ["pick", "child2", "both", "in"],
    ["often", "child", "hide", "in"],
  ],
});
const weights = (g: BrainGraph) => g.nodes["pick"]?.inputs["weights"];
const START = "random(wait, condition>dodge, sequence)";

test("ids_are_uuid_v7_in_time_order", () => {
  const id = freshId(1_800_000_000_000);
  expect(id).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  expect(id < freshId(1_800_000_000_001)).toBe(true);
  expect(parseInt(id.replace("-", "").slice(0, 12), 16)).toBe(1_800_000_000_000);
});

test("a_brain_is_built_from_nothing", () => {
  let g: BrainGraph = { id: "g", kind: "Behavior", layout: {}, nodes: {}, exec: [] };
  const add = (op: string) => {
    const b = cards(g);
    g = done(g, addStep(b, g, LIBRARY, `behavior.${op}`, slotFor(b, g, LIBRARY, undefined)));
  };
  add("selector");
  add("wait");
  add("dodge");
  expect(shape(g)).toBe("selector(wait, dodge)");
  // A step starts with values that work.
  const wait = Object.values(g.nodes).find((n) => n.op === "behavior.wait");
  expect(wait?.inputs).toEqual({ seconds: { Value: { Float: 1 } } });
  expect(addStep(cards(g), g, LIBRARY, "behavior.wait", { parent: undefined, index: 0 })).toHaveProperty("refused");
});

test("steps_go_where_they_are_put_and_keep_their_chances", () => {
  const g = brain();
  const b = cards(g);
  const added = done(g, addStep(b, g, LIBRARY, "behavior.wait", { parent: "pick", index: 1 }));
  expect(shape(added)).toBe("random(wait, wait, condition>dodge, sequence)");
  expect(weights(added)).toEqual(text("5, 1, 3, 1"));
  expect(addStep(b, g, LIBRARY, "behavior.wait", { parent: "rest", index: 0 })).toHaveProperty("refused");
  // By a card that takes no steps, a new one goes after it.
  expect(slotFor(b, g, LIBRARY, b.cards["rest"])).toEqual({ parent: "pick", index: 1 });
  expect(slotFor(b, g, LIBRARY, b.cards["both"])).toEqual({ parent: "both", index: 0 });
});

test("a_card_moves_with_its_guards_branch_and_chance", () => {
  const g = brain();
  const b = cards(g);
  const move = (id: string, parent: string, index: number) => done(g, moveCard(b, g, LIBRARY, id, { parent, index }));
  const first = move("hide", "pick", 0);
  expect(shape(first)).toBe("random(condition>dodge, wait, sequence)");
  expect(weights(first)).toEqual(text("3, 5, 1"));
  const last = move("rest", "pick", 3);
  expect(shape(last)).toBe("random(condition>dodge, sequence, wait)");
  expect(weights(last)).toEqual(text("3, 1, 5"));
  const under = move("hide", "both", 0);
  expect(shape(under)).toBe("random(wait, sequence(condition>dodge))");
  expect(weights(under)).toEqual(text("5, 1"));
  // Dropped where it was, nothing is written.
  expect(moveCard(b, g, LIBRARY, "hide", { parent: "pick", index: 1 })).toEqual({ edits: [], select: "hide" });
  expect(moveCard(b, g, LIBRARY, "hide", { parent: "pick", index: 2 })).toEqual({ edits: [], select: "hide" });
  expect(moveCard(b, g, LIBRARY, "pick", { parent: "both", index: 0 })).toHaveProperty("refused");
});

test("guards_go_on_and_come_off_and_a_delete_takes_the_branch", () => {
  const g = brain();
  const hide = cards(g).cards["hide"];
  if (hide === undefined) throw new Error("no card");
  const timed = done(g, addGuard(g, LIBRARY, "behavior.cooldown", hide));
  expect(shape(timed)).toBe("random(wait, condition>cooldown>dodge, sequence)");
  const [guard] = hide.guards;
  if (guard === undefined) throw new Error("no guard");
  expect(shape(done(g, removeGuard(g, guard)))).toBe("random(wait, dodge, sequence)");
  const less = done(g, removeCard(cards(g), g, "hide"));
  expect(shape(less)).toBe("random(wait, sequence)");
  expect(weights(less)).toEqual(text("5, 1"));
  expect(less.nodes["often"]).toBeUndefined();
  expect(Object.keys(done(g, removeCard(cards(g), g, "pick")).nodes)).toEqual(["root"]);
});

test("steps_under_a_utility_get_an_option_and_lose_it_when_they_leave", () => {
  let g = brain();
  g = done(g, addStep(cards(g), g, LIBRARY, "behavior.utility", { parent: "pick", index: 3 }));
  const best = Object.keys(g.nodes).find((id) => g.nodes[id]?.op === "behavior.utility") ?? "";
  g = done(g, moveCard(cards(g), g, LIBRARY, "hide", { parent: best, index: 0 }));
  expect(shape(g)).toBe("random(wait, sequence, utility(option>condition>dodge))");
  const option = Object.values(g.nodes).find((n) => n.op === "behavior.option");
  expect(option?.inputs["name"]).toEqual(text("Hide"));
  const guard = cards(g).cards["hide"]?.guards[0];
  if (guard === undefined) throw new Error("no option");
  expect(removeGuard(g, guard)).toHaveProperty("refused");
  g = done(g, moveCard(cards(g), g, LIBRARY, "hide", { parent: "both", index: 0 }));
  expect(shape(g)).toBe("random(wait, sequence(condition>dodge), utility)");
  expect(Object.values(g.nodes).some((n) => n.op === "behavior.option")).toBe(false);
});

test("a_copy_is_whole_and_brings_its_keys_to_another_brain", () => {
  const g = brain();
  const copied = copyCard(cards(g), g, "hide");
  if (copied === undefined) throw new Error("nothing copied");
  const twice = done(g, pasteCard(cards(g), g, LIBRARY, copied, { parent: "pick", index: 3 }));
  expect(shape(twice)).toBe("random(wait, condition>dodge, sequence, condition>dodge)");
  expect(Object.values(twice.labels ?? {})).toEqual([g.labels?.["hide"], g.labels?.["hide"]]);
  expect(twice.variables).toEqual(g.variables);
  const other: BrainGraph = { id: "h", kind: "Behavior", layout: {}, nodes: {}, exec: [] };
  const pasted = done(other, pasteCard(cards(other), other, LIBRARY, copied, { parent: undefined, index: 0 }));
  expect(shape(pasted)).toBe("condition>dodge");
  expect(pasted.variables?.map((v) => v.name)).toEqual(["scared"]);
});

test("a_dragged_card_lands_on_a_step_or_in_a_gap", () => {
  const b = cards(brain());
  const at = layout(b, new Set());
  const holds = (id: string) => ["pick", "both"].includes(id);
  const over = (id: string, down = 0) => {
    const p = at[id];
    if (p === undefined) throw new Error(id);
    return { x: p.x + CARD_WIDTH / 2, y: p.y + p.height / 2 + down };
  };
  expect(dropAt(b, at, holds, "rest", over("both"))).toMatchObject({ parent: "both", index: 0 });
  const above = { x: over("rest").x, y: (at["rest"]?.y ?? 0) - 7 };
  expect(dropAt(b, at, holds, "both", above)).toMatchObject({ parent: "pick", index: 0 });
  const between = { x: over("hide").x, y: (at["hide"]?.y ?? 0) - 7 };
  expect(dropAt(b, at, holds, "both", between)).toMatchObject({ parent: "pick", index: 1 });
  expect(dropAt(b, at, holds, "rest", { x: -900, y: 0 })).toBeUndefined();
  // Never under itself.
  expect(dropAt(b, at, holds, "pick", over("both"))).toBeUndefined();
});

test("typed_values_are_checked", () => {
  expect(readValue("f32", " 2.5 ")).toEqual({ value: { Float: 2.5 } });
  for (const [ty, typed] of [
    ["f32", "two"],
    ["f32", ""],
    ["i32", "1.5"],
    ["i32", "99999999999"],
  ] as const)
    expect(readValue(ty, typed)).toHaveProperty("wrong");
  expect(readValue("i32", "3")).toEqual({ value: { Int: 3 } });
  expect(readValue("bool", "true")).toEqual({ value: { Bool: true } });
});

test("the_palette_groups_steps_and_leaves_out_what_the_editor_makes", () => {
  const all = paletteOf(LIBRARY, "");
  expect(all.map(([group]) => group)).toEqual(["Choosing and ordering", "Doing", "On top of a step"]);
  expect(all.flatMap(([, ops]) => ops)).not.toContain("behavior.option");
  expect(all.flatMap(([, ops]) => ops)).not.toContain("behavior.root");
  expect(paletteOf(LIBRARY, "WAIT")).toEqual([["Doing", ["behavior.wait"]]]);
  expect(paletteOf(LIBRARY, "zzz")).toEqual([]);
});

async function open(extra: Partial<BrainReading> = {}, handlers: FakeEngine["handlers"] = {}) {
  let graph = brain();
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "graph.list_nodes": () => ({ nodes: LIBRARY }),
    "ai.brain_read": () => ({
      graph,
      order: ["pick", "rest", "often", "hide", "both"],
      problems: [],
      editable: true,
      ...extra,
    }),
    "graph.apply": (p) => {
      graph = applied(graph, p["edits"] as GraphEdit[]);
      queueMicrotask(() => act(() => engine.event({ topic: "edit", method: "graph.apply", actor: "human:local" })));
      return { ok: true };
    },
    ...handlers,
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const onOpenBrain = vi.fn();
  render(
    <BrainPanel session={session} path="ai/pup.graph.ron" onOpenGraph={() => undefined} onOpenBrain={onOpenBrain} />,
  );
  await screen.findByTestId("brain-card-pick");
  return { engine, onOpenBrain, now: () => shape(graph), graph: () => graph };
}

test("the_panel_adds_moves_copies_and_deletes_by_key_and_button", async () => {
  const { now, engine } = await open();
  await screen.findByRole("button", { name: "Wait" });
  fireEvent.click(screen.getByTestId("brain-card-both"));
  // Two gestures in a row: the second sees what the first did.
  fireEvent.click(screen.getByRole("button", { name: "Wait" }));
  await waitFor(() => expect(now()).toBe("random(wait, condition>dodge, sequence(wait))"));
  fireEvent.click(screen.getByTestId("brain-card-hide"));
  const panel = screen.getByRole("group", { name: "Behavior: ai/pup.graph.ron" });
  fireEvent.keyDown(panel, { key: "ArrowUp", altKey: true });
  await waitFor(() => expect(now()).toBe("random(condition>dodge, wait, sequence(wait))"));
  fireEvent.keyDown(panel, { key: "c", metaKey: true });
  fireEvent.keyDown(panel, { key: "v", metaKey: true });
  await waitFor(() => expect(now()).toBe("random(condition>dodge, condition>dodge, wait, sequence(wait))"));
  fireEvent.click(screen.getByTestId("brain-card-hide"));
  fireEvent.keyDown(panel, { key: "Delete" });
  await waitFor(() => expect(now()).toBe("random(condition>dodge, wait, sequence(wait))"));
  // Each was one undo step, as the person at the editor.
  expect(engine.called("graph.apply").map((c) => c["actor"])).toEqual(Array(4).fill("human:local"));
  // Typing in a field is only typing.
  fireEvent.keyDown(screen.getByRole("searchbox", { name: "Add a step" }), { key: "Delete" });
  expect(engine.called("graph.apply")).toHaveLength(4);
});

test("quick_gestures_build_on_each_other_and_a_second_delete_does_nothing", async () => {
  const { now, engine } = await open();
  fireEvent.click(screen.getByTestId("brain-card-both"));
  // No waiting between them: the second goes under the first.
  fireEvent.click(await screen.findByRole("button", { name: "Selector" }));
  fireEvent.click(screen.getByRole("button", { name: "Dodge" }));
  await waitFor(() => expect(now()).toBe("random(wait, condition>dodge, sequence(selector(dodge)))"));
  const panel = screen.getByRole("group", { name: "Behavior: ai/pup.graph.ron" });
  fireEvent.click(screen.getByTestId("brain-card-hide"));
  const reads = engine.called("ai.brain_read").length;
  fireEvent.keyDown(panel, { key: "Delete" });
  fireEvent.keyDown(panel, { key: "Delete" });
  await waitFor(() => expect(engine.called("ai.brain_read").length).toBeGreaterThanOrEqual(reads + 2));
  await waitFor(() => expect(now()).toBe("random(wait, sequence(selector(dodge)))"));
  await act(() => new Promise((r) => setTimeout(r, 30)));
  fireEvent.keyDown(panel, { key: "Delete" });
  await act(() => new Promise((r) => setTimeout(r, 30)));
  expect(now()).toBe("random(wait, sequence(selector(dodge)))");
});

test("settings_names_and_notes_are_edited_and_checked", async () => {
  const { graph, engine } = await open();
  fireEvent.click(screen.getByTestId("brain-card-rest"));
  const details = within(await screen.findByRole("complementary", { name: "Step details" }));
  const seconds = await details.findByRole("textbox", { name: /^Seconds/ });
  fireEvent.change(seconds, { target: { value: "soon" } });
  fireEvent.keyDown(seconds, { key: "Enter" });
  expect(details.getByRole("alert").textContent).toBe("This is a number.");
  expect(engine.called("graph.apply")).toHaveLength(0);
  fireEvent.change(seconds, { target: { value: "4.5" } });
  fireEvent.keyDown(seconds, { key: "Enter" });
  await waitFor(() => expect(graph().nodes["rest"]?.inputs["seconds"]).toEqual({ Value: { Float: 4.5 } }));
  const note = details.getByRole("textbox", { name: "Note" });
  fireEvent.change(note, { target: { value: "Naps.\nLong ones." } });
  fireEvent.blur(note);
  await waitFor(() => expect(graph().labels?.["rest"]).toEqual({ name: "", note: "Naps.\nLong ones." }));
});

test("apply_shows_whether_play_runs_an_older_brain", async () => {
  const { engine } = await open(
    { play: "older" },
    { "ai.apply": () => ({ restarted: false, saved: null, recording: null }) },
  );
  fireEvent.click(screen.getByRole("button", { name: "Apply" }));
  await waitFor(() => expect(engine.called("ai.apply")).toEqual([{ path: "ai/pup.graph.ron" }]));
  expect(await screen.findByText(/Applied: actors decide afresh/)).toBeTruthy();
});

test("a_brain_actors_run_already_or_one_with_problems_cannot_be_applied", async () => {
  await open({ play: "current" });
  expect((screen.getByRole("button", { name: "Applied" }) as HTMLButtonElement).disabled).toBe(true);
});

test("a_broken_brain_cannot_be_applied", async () => {
  const problems = [{ code: "x", message: "no", node_id: "rest", pin: null, suggestion: "" }];
  await open({ play: "older", problems: problems as unknown as BrainReading["problems"] });
  expect((screen.getByRole("button", { name: "Apply" }) as HTMLButtonElement).disabled).toBe(true);
});

test("applying_while_recording_asks_and_cancel_changes_nothing", async () => {
  const { engine } = await open(
    { play: "older" },
    {
      "ai.apply": (p) => {
        if (p["restart"] !== true) throw new RpcFailure(-32022, "being recorded", { kind: "PlayRecorded" });
        return { restarted: true, saved: "a.replay.ron", recording: "a-2.replay.ron" };
      },
    },
  );
  const press = () => fireEvent.click(screen.getByRole("button", { name: "Apply" }));
  press();
  const dialog = await screen.findByRole("dialog", { name: "Play is being recorded" });
  expect(dialog.textContent).toContain("no longer replay");
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(engine.called("ai.apply")).toHaveLength(1);
  press();
  fireEvent.click(await screen.findByRole("button", { name: "Apply and restart" }));
  expect(await screen.findByText(/saved as a.replay.ron; the new one goes to a-2.replay.ron/)).toBeTruthy();
  expect(engine.called("ai.apply").at(-1)).toEqual({ path: "ai/pup.graph.ron", restart: true });
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a_text_brain_offers_a_graph_made_from_it", async () => {
  const { onOpenBrain } = await open(
    { editable: false },
    { "ai.convert": () => ({ path: "ai/pup.graph.ron", nodes: 5 }) },
  );
  expect(screen.queryByRole("searchbox", { name: "Add a step" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Convert" }));
  await waitFor(() => expect(onOpenBrain).toHaveBeenCalledWith("ai/pup.graph.ron"));
});

test("a_new_brain_never_replaces_a_file", async () => {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "project.files": () => ({ files: [{ path: "ai/pup.graph.ron" }] }),
    "graph.apply": () => ({ ok: true }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  await expect(makeBrain(session, "ai/pup.graph.ron")).rejects.toThrow("already exists");
  expect(engine.called("graph.apply")).toHaveLength(0);
  await makeBrain(session, "ai/kit.graph.ron");
  expect(engine.called("graph.apply")[0]).toMatchObject({ path: "ai/kit.graph.ron", kind: "Behavior" });
  expect(shape(brain())).toBe(START);
});

test("a_new_profile_and_query_never_replace_a_file", async () => {
  let saved = true;
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "file.write": () => ({ saved, version: "1" }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  await makeProfile(session, "ai/pup.profile.ron", "ai/pup.graph.ron");
  await makeQuery(session, "ai/spot.query.ron");
  const [profile, query] = engine.called("file.write") as { path: string; text: string }[];
  expect(profile).toMatchObject({ path: "ai/pup.profile.ron" });
  expect(profile?.text).toContain('brain: "ai/pup.graph.ron"');
  expect(query).toMatchObject({ path: "ai/spot.query.ron" });
  // No version: the engine writes only where nothing is.
  expect(profile).not.toHaveProperty("version");
  saved = false;
  await expect(makeProfile(session, "ai/pup.profile.ron", "")).rejects.toThrow("already exists");
  await expect(makeQuery(session, "ai/spot.query.ron")).rejects.toThrow("already exists");
});
