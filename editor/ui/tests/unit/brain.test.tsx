// A brain's tab (M23b 23b.1, ADR-0304): cards, numbers and places against the engine's own order
// for the test room's five brains (fixtures `concordia-ai`'s tests keep fresh), plain words, steps
// linked to nothing, problems on their card, folding, search and details.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { beforeEach, expect, test, vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { above, below, type BrainReading, cardsOf, matches, titleOf } from "../../src/behavior/brain";
import { BrainPanel } from "../../src/behavior/BrainPanel";
import { brainName, isTree, mayBeBrain } from "../../src/behavior/files";
import { CARD_WIDTH, layout } from "../../src/behavior/layout";
import { graphTab } from "../../src/behavior/open";
import { settings, wordsOf } from "../../src/behavior/words";
import { EditorSession } from "../../src/engine/session";
import type { Input } from "../../src/graph/model";
import { INITIAL, openTab } from "../../src/workspace/tabs";
import { FakeEngine, oneEntity, RpcFailure } from "./support/engine";

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;
beforeEach(() => vi.stubGlobal("requestAnimationFrame", () => 0));

const BRAINS = ["skirmisher", "shooter", "caller", "protector", "grazer"];
const NONE: ReadonlySet<string> = new Set();
const read = (name: string): BrainReading => ({
  problems: [],
  editable: false,
  ...(JSON.parse(readFileSync(join(__dirname, `../fixtures/brains/${name}.json`), "utf8")) as Pick<
    BrainReading,
    "graph" | "order"
  >),
});
const value = (v: string | number | boolean): Input => ({
  Value: (typeof v === "string" ? { Text: v } : typeof v === "number" ? { Float: v } : { Bool: v }) as never,
});

/** root → pick(rest | far → walk), a step linked to nothing, and a scored value. */
const small = (): BrainReading => ({
  editable: true,
  problems: [],
  order: ["pick", "calm", "rest", "walk"],
  graph: {
    id: "g",
    kind: "Behavior",
    layout: {},
    variables: [{ name: "in_danger", ty: "bool" }],
    nodes: {
      root: { op: "behavior.root", inputs: {} },
      pick: { op: "behavior.selector", inputs: {} },
      calm: { op: "behavior.condition", inputs: { key: value("in_danger"), value: value("false") } },
      rest: { op: "behavior.wait", inputs: { seconds: value(0.30000001192092896) } },
      walk: { op: "behavior.wander", inputs: { radius: value(8) } },
      lost: { op: "behavior.dodge", inputs: {} },
    },
    exec: [
      ["pick", "child1", "walk", "in"],
      ["root", "child", "pick", "in"],
      ["calm", "child", "rest", "in"],
      ["pick", "child0", "calm", "in"],
    ],
    labels: { rest: { name: "Doze", note: "Longer in the sun." }, calm: { name: "All quiet" } },
  },
});

test.each(BRAINS)("%s_shows_every_step_once_with_the_engines_number", (name) => {
  const reading = read(name);
  const brain = cardsOf(reading);
  const parts = Object.values(brain.cards).flatMap((c) => [...c.guards, c.step]);
  expect(parts.map((p) => p.id).sort()).toEqual([...reading.order].sort());
  for (const p of parts) expect(reading.order[p.number ?? -1]).toBe(p.id);
  expect(brain.loose).toEqual([]);
  // Walking the cards top to bottom gives the engine's order.
  const walked = [brain.root ?? "", ...below(brain.cards, brain.root ?? "")];
  const ids = walked.flatMap((id) => [...(brain.cards[id]?.guards ?? []).map((g) => g.id), id]);
  expect(ids).toEqual(reading.order);
  // Every step has words: none falls back to its op's name with nothing filled in.
  for (const p of parts) expect(p.words, p.op).not.toContain("?");
});

test.each(BRAINS)("%s_arranges_itself_left_to_right_in_order_without_overlaps", (name) => {
  const brain = cardsOf(read(name));
  const at = layout(brain, NONE);
  expect(Object.keys(at)).toHaveLength(Object.keys(brain.cards).length);
  expect(layout(brain, NONE)).toEqual(at);
  const of = (id: string) => at[id] ?? { x: NaN, y: NaN, height: NaN };
  const all = Object.values(brain.cards);
  for (const card of all)
    if (card.parent !== undefined) expect(of(card.id).x).toBeGreaterThan(of(card.parent).x + CARD_WIDTH);
  for (const x of new Set(all.map((c) => of(c.id).x))) {
    const column = all.filter((c) => of(c.id).x === x);
    column.sort((a, b) => (a.step.number ?? 0) - (b.step.number ?? 0));
    column.slice(1).forEach((card, i) => {
      const before = of(column[i]?.id ?? "");
      expect(of(card.id).y).toBeGreaterThan(before.y + before.height);
    });
  }
});

test("guards_sit_on_the_card_they_guard_and_loose_steps_are_listed", () => {
  const brain = cardsOf(small());
  expect(brain.root).toBe("pick");
  expect(brain.cards["pick"]?.children).toEqual(["rest", "walk"]);
  const rest = brain.cards["rest"];
  expect(rest?.guards.map((g) => [g.number, g.name, g.words])).toEqual([[1, "All quiet", "if not in danger"]]);
  expect(rest?.step).toMatchObject({ number: 2, name: "Doze", words: "Wait 0.3 s", note: "Longer in the sun." });
  expect(brain.loose).toEqual(["lost"]);
  const at = layout(brain, NONE);
  expect(at["lost"]?.y).toBeGreaterThan((at["walk"]?.y ?? 0) + 60);
  expect(above(brain.cards, "rest")).toEqual(["pick"]);
});

test("a_broken_brain_still_shows_everything_it_holds", () => {
  const b = small();
  // Two steps that only lead to each other, a guard with no step, and a link to nowhere.
  b.graph.nodes["a"] = { op: "behavior.sequence", inputs: {} };
  b.graph.nodes["b"] = { op: "behavior.dance", inputs: {} };
  b.graph.nodes["bare"] = { op: "behavior.cooldown", inputs: { seconds: value(5) } };
  b.graph.exec.push(["a", "child0", "b", "in"], ["b", "child0", "a", "in"], ["pick", "child2", "gone", "in"]);
  b.graph.exec.push(["pick", "child3", "bare", "in"]);
  const brain = cardsOf(b);
  const shown = Object.values(brain.cards).flatMap((c) => [...c.guards.map((g) => g.id), c.id]);
  expect(shown.sort()).toEqual(["a", "b", "bare", "calm", "lost", "pick", "rest", "walk"]);
  expect(brain.loose.sort()).toEqual(["a", "lost"]);
  expect(brain.cards["b"]?.step.words).toBe("Dance");
  expect(Object.keys(layout(brain, NONE))).toHaveLength(Object.keys(brain.cards).length);
  // An empty brain has no cards.
  const empty = { graph: { ...b.graph, nodes: {}, exec: [] }, order: [], problems: [] };
  expect(cardsOf(empty)).toEqual({ cards: {}, loose: [], problems: [] });
});

test("an_option_and_what_scores_it_show_on_its_step", () => {
  const b = small();
  b.graph.nodes["pick"] = { op: "behavior.utility", inputs: {} };
  b.graph.nodes["opt"] = { op: "behavior.option", inputs: { name: value("stretch"), factor0: { Link: ["s", "out"] } } };
  b.graph.nodes["s"] = { op: "utility.linear", inputs: { x: { Link: ["v", "value"] }, slope: value(2) } };
  b.graph.nodes["v"] = { op: "var.get.energy_left", inputs: {} };
  b.graph.exec = [
    ["root", "child", "pick", "in"],
    ["pick", "child0", "opt", "in"],
    ["opt", "child", "walk", "in"],
  ];
  b.problems = [
    { code: "type_mismatch", message: "slope is odd", node_id: "s", pin: "slope", suggestion: "" },
    { code: "kind_rule", message: "no home", node_id: null, pin: null, suggestion: "" },
  ] as unknown as BrainReading["problems"];
  const brain = cardsOf(b);
  const walk = brain.cards["walk"];
  expect(walk?.guards.map((g) => g.words)).toEqual(["“stretch”"]);
  expect(walk?.problems).toEqual(["slope is odd"]);
  expect(brain.problems).toEqual(["no home"]);
  const rows = settings(b.graph.nodes, "behavior.option", b.graph.nodes["opt"]?.inputs ?? {});
  expect(rows).toContainEqual(["Factor0", "linear(energy left, slope 2)"]);
  // Values are never listed as steps of their own.
  expect(brain.loose).not.toContain("s");
});

test("steps_read_as_plain_words", () => {
  const say = (op: string, inputs: Record<string, string | number | boolean>) =>
    wordsOf(`behavior.${op}`, Object.fromEntries(Object.entries(inputs).map(([k, v]) => [k, value(v)])));
  expect(say("condition", { key: "threat", op: "set" })).toBe("if threat is set");
  expect(say("condition", { key: "in_danger", op: "eq", value: "true" })).toBe("if in danger");
  expect(say("condition", { key: "in_danger", op: "ne", value: "true" })).toBe("if not in danger");
  expect(say("condition", { key: "group.target_hp", op: "lt", value: "0.3" })).toBe("if the group's target hp < 0.3");
  expect(say("move_to", { key: "call_position", run: true, follow: true })).toBe("Run to call position, keeping up");
  expect(say("set_key", { key: "call" })).toBe("Forget call");
  expect(say("find_position", { query: "ai/behind_cover.query.ron", key: "place" })).toBe(
    "Find place with behind cover",
  );
  expect(say("loop", {})).toBe("again and again");
  expect(say("loop", { count: 3 })).toBe("3 times");
});

test("search_reads_names_words_and_notes", () => {
  const { cards } = cardsOf(small());
  const found = (text: string) =>
    Object.values(cards)
      .filter((c) => matches(c, text))
      .map(titleOf);
  expect(found("doze")).toEqual(["Doze"]);
  expect(found("not in danger")).toEqual(["Doze"]);
  expect(found("sun")).toEqual(["Doze"]);
  expect(found("wander")).toEqual(["Wander 8 m"]);
});

test("brains_open_in_their_own_tab_and_other_graphs_in_the_graph_panel", async () => {
  const kinds: Record<string, string> = { "ai/goat.graph.ron": "Behavior", "graphs/door.graph.ron": "Event" };
  const { session, engine } = await connect({
    "graph.read": (p) => {
      const kind = kinds[String(p["path"])];
      if (kind === undefined) throw new RpcFailure(-32000, "no file");
      return { graph: { kind } };
    },
  });
  expect(await graphTab(session, "ai/goat.graph.ron")).toEqual({ kind: "behavior", path: "ai/goat.graph.ron" });
  expect(await graphTab(session, "graphs/door.graph.ron")).toEqual({ kind: "graph", path: "graphs/door.graph.ron" });
  expect(await graphTab(session, "graphs/gone.graph.ron")).toEqual({ kind: "graph", path: "graphs/gone.graph.ron" });
  const asked = engine.called("graph.read").length;
  expect(await graphTab(session, "ai/goat.bt.ron")).toEqual({ kind: "behavior", path: "ai/goat.bt.ron" });
  expect(engine.called("graph.read")).toHaveLength(asked);

  expect(openTab(INITIAL, { kind: "behavior", path: "ai/goat.bt.ron" }).active).toBe("behavior:ai/goat.bt.ron");
  expect(openTab(INITIAL, { kind: "behavior", path: "ai/goat.ron" })).toBe(INITIAL);
  expect([brainName("ai/goat.bt.ron"), brainName("ai/goat.graph.ron")]).toEqual(["goat", "goat"]);
  expect([isTree("ai/goat.graph.ron"), mayBeBrain(".bt.ron"), mayBeBrain("ai/.bt.ron")]).toEqual([false, false, false]);
});

async function connect(handlers: FakeEngine["handlers"]) {
  const engine = new FakeEngine({ ...oneEntity({ translation: [0, 0, 0] }), ...handlers });
  const session = await EditorSession.open(new EngineClient(engine));
  return { engine, session };
}

async function open(reading: () => BrainReading) {
  const { engine, session } = await connect({ "ai.brain_read": reading });
  const onOpenGraph = vi.fn();
  const onAgentEdit = vi.fn();
  render(
    <div style={{ width: 1200, height: 800 }}>
      <BrainPanel session={session} path="ai/goat.graph.ron" onOpenGraph={onOpenGraph} onAgentEdit={onAgentEdit} />
    </div>,
  );
  await screen.findByTestId("brain-card-pick");
  return { engine, onOpenGraph, onAgentEdit };
}
const edit = (actor: string) => ({ topic: "edit", kind: "commit", actor });

test("a_brain_folds_searches_and_shows_its_details", async () => {
  const { onOpenGraph } = await open(small);
  const details = () => screen.getByRole("complementary");
  expect(within(details()).getByText("in danger")).toBeTruthy();
  expect(screen.getByText("4 steps, no problems")).toBeTruthy();
  expect(screen.getByText("Linked to nothing: these never run")).toBeTruthy();
  expect(screen.getByRole("img", { name: "Doze has a note" })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Fold Pick the first that works" }));
  expect(screen.queryByTestId("brain-card-rest")).toBeNull();
  expect(screen.getByRole("button", { name: "Unfold Pick the first that works" }).textContent).toBe("+2");

  // Enter opens the fold that hides the match, and picks it.
  const find = screen.getByRole("searchbox", { name: "Find a step" });
  fireEvent.change(find, { target: { value: "doze" } });
  expect(screen.getByText("1 match")).toBeTruthy();
  fireEvent.keyDown(find, { key: "Enter" });
  expect(screen.getByTestId("brain-card-rest").dataset["selected"]).toBe("true");
  expect(screen.getByTestId("brain-card-walk").dataset["dim"]).toBe("true");
  expect(within(details()).getByText("Longer in the sun.")).toBeTruthy();
  expect(within(details()).getByText("0.3")).toBeTruthy();
  expect(within(details()).getByRole("region", { name: "All quiet" })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Edit as graph" }));
  expect(onOpenGraph).toHaveBeenCalledOnce();
});

test("an_edit_by_anyone_shows_and_a_text_brain_cannot_be_edited", async () => {
  let reading = small();
  const { engine, onAgentEdit } = await open(() => reading);
  // An edit to some other file changes nothing here.
  act(() => engine.event(edit("agent:test#1")));
  await waitFor(() => expect(engine.called("ai.brain_read")).toHaveLength(2));
  expect(onAgentEdit).not.toHaveBeenCalled();

  reading = { ...small(), editable: false };
  reading.graph.labels = { pick: { name: "The goat's day" } };
  reading.problems = [
    { code: "unknown_pin", message: "too far", node_id: "walk", pin: "radius", suggestion: "" },
  ] as unknown as BrainReading["problems"];
  act(() => engine.event(edit("agent:test#1")));
  expect(await screen.findByText("The goat's day")).toBeTruthy();
  expect(screen.getByTestId("brain-card-walk").dataset["state"]).toBe("invalid");
  expect(within(screen.getByTestId("brain-card-walk")).getByRole("note").textContent).toBe("too far");
  expect(screen.getByText("1 problem")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Edit as graph" })).toBeNull();
  expect(onAgentEdit).toHaveBeenCalled();
});
