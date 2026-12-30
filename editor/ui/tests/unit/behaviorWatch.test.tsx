// Watching an actor think (M23b 23b.4): what was true at a moment, the lit cards and scores, and
// when the engine is asked.
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { type BrainGraph, type BrainReading, cardsOf } from "../../src/behavior/brain";
import { BrainPanel } from "../../src/behavior/BrainPanel";
import { type Entry, frameOf, type History, knownText, litOf, settled } from "../../src/behavior/watch";
import { useActorOf } from "../../src/behavior/useActorOf";
import { EditorSession } from "../../src/engine/session";
import { FakeEngine, type Handler, oneEntity } from "./support/engine";

const entry = (node: number, event: string, tick: number, extra: Partial<Entry> = {}): Entry => ({
  tick,
  last_tick: tick,
  times: 1,
  node,
  kind: "Wait",
  name: "",
  event,
  child: null,
  scores: [],
  why: "",
  ...extra,
});
const chose = (tick: number, child: number, scores: number[]) =>
  entry(0, "chose", tick, { child, scores, why: "utility", kind: "UtilitySelector" });

/** It hid, then saw someone, then ate; and it forgot its worry on the way. */
const HISTORY: History = {
  tick: 100,
  entries: [entry(1, "stopped", 60, { why: "a better choice" }), chose(90, 1, [0.2, 0.9]), entry(2, "started", 60)],
  moments: [
    { tick: 10, running: [0, 1], did: [chose(10, 0, [0.8, 0.1]), entry(1, "started", 10)], learned: [] },
    {
      tick: 40,
      running: [0, 1],
      did: [],
      learned: [
        { key: "threat", was: "None", now: { Entity: "e1" } },
        { key: "worry", was: { Float: 1 }, now: { Float: 0.5 } },
      ],
    },
    {
      tick: 60,
      running: [0, 2],
      did: [entry(1, "stopped", 60, { why: "a better choice" }), chose(60, 1, [0.2, 0.7]), entry(2, "started", 60)],
      learned: [{ key: "worry", was: { Float: 0.5 }, now: "None" }],
    },
  ],
  knows: { threat: { Entity: "e1" } },
};

test("a_moment_shows_what_ran_and_what_it_knew_then", () => {
  const now = frameOf(HISTORY);
  expect([now.tick, [...now.running]]).toEqual([100, [0, 2]]);
  expect(now.knows).toEqual({ threat: { Entity: "e1" } });
  expect(now.last.get(0)?.scores).toEqual([0.2, 0.9]);
  expect(now.lately[0]?.event).toBe("chose");
  const saw = frameOf(HISTORY, 1);
  expect([saw.tick, [...saw.running]]).toEqual([40, [0, 1]]);
  expect(saw.knows).toEqual({ threat: { Entity: "e1" }, worry: { Float: 0.5 } });
  expect(saw.last.get(1)?.event).toBe("started");
  expect(frameOf(HISTORY, 0).knows).toEqual({ worry: { Float: 1 } });
  // An actor that did nothing yet.
  expect(frameOf({ tick: 1, entries: [], moments: [], knows: {} }).running.size).toBe(0);
});

test("the_tick_between_two_rounds_is_no_moment_of_its_own", () => {
  const done = { tick: 70, running: [], did: [entry(2, "succeeded", 70)], learned: [] };
  const again = { tick: 71, running: [0, 1], did: [entry(1, "started", 71)], learned: [] };
  const joined = settled({ ...HISTORY, moments: [...HISTORY.moments, done, again] }).moments;
  expect(joined.map((m) => m.tick)).toEqual([10, 40, 60, 71]);
  expect(joined.at(-1)?.did.map((e) => e.event)).toEqual(["succeeded", "started"]);
  // Just done: what ran stays shown. Done for a while: nothing runs.
  const shown = (tick: number) => settled({ ...HISTORY, tick, moments: [...HISTORY.moments, done] }).moments;
  expect(shown(70).at(-1)?.running).toEqual([0, 2]);
  expect(frameOf({ ...HISTORY, moments: shown(70) }, 1).knows).toEqual(frameOf(HISTORY, 1).knows);
  expect(shown(90).at(-1)?.running).toEqual([]);
});

test("known_values_read_as_words", () => {
  const names = { e1: "Player" };
  const said = [{ Entity: "e1" }, { Entity: "e2" }, { Bool: true }, { Float: 0.333 }, { Text: "to_me" }, "None"];
  expect(said.map((v) => knownText(v, names))).toEqual(["Player", "someone", "yes", "0.33", "to me", "not set"]);
});

const wait = { op: "behavior.wait", inputs: { seconds: { Value: { Float: 1 } } } };
const option = (name: string) => ({ op: "behavior.option", inputs: { name: { Value: { Text: name } } } });
const GRAPH = {
  id: "g",
  kind: "Behavior",
  nodes: {
    top: { op: "behavior.root", inputs: {} },
    pick: { op: "behavior.utility", inputs: {} },
    hide: option("hide"),
    eat: option("eat"),
    hiding: wait,
    eating: wait,
  },
  exec: [
    ["top", "child", "pick", "in"],
    ["pick", "child0", "hide", "in"],
    ["pick", "child1", "eat", "in"],
    ["hide", "child", "hiding", "in"],
    ["eat", "child", "eating", "in"],
  ],
  layout: {},
  variables: [],
} as unknown as BrainGraph;
const reading = (over: Partial<BrainReading> = {}): BrainReading => ({
  graph: GRAPH,
  order: ["pick", "hiding", "eating"],
  problems: [],
  editable: true,
  play: "current",
  ...over,
});

test("steps_light_by_the_numbers_of_the_brain_that_ran", () => {
  // Since edited: the two steps swapped places, so the file numbers them the other way round.
  const brain = cardsOf(reading({ order: ["pick", "eating", "hiding"] }));
  const lit = litOf(frameOf(HISTORY), brain, reading().order);
  expect([...lit.running]).toEqual(["pick", "eating"]);
  expect([...lit.scores]).toEqual([
    ["hiding", 0.2],
    ["eating", 0.9],
  ]);
  expect(lit.last.get("hiding")?.why).toBe("a better choice");
});

const ACTORS = ["a1", "a2"].map((id) => ({
  id,
  components: { Name: "Pup", "ai.Brain": { tree: "ai/pup.graph.ron" } },
}));

async function connect(handlers: Record<string, Handler> = {}) {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "ai.brain_read": () => reading(),
    "graph.list_nodes": () => ({ nodes: {} }),
    "query.run": () => ({ rows: ACTORS }),
    "ai.history": () => HISTORY,
    "entity.get": () => ({ id: "e1", components: { Name: "Player" } }),
    "sim.pause": () => ({}),
    ...handlers,
  });
  return { engine, session: await EditorSession.open(new EngineClient(engine)) };
}

const panel = (session: EditorSession, active = true, selected?: string) => (
  <BrainPanel
    session={session}
    path="ai/pup.graph.ron"
    onOpenGraph={() => undefined}
    active={active}
    watched={selected}
  />
);
const lit = () =>
  [...document.querySelectorAll('[data-running="true"]')].map((c) => c.getAttribute("data-testid")?.slice(11));

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;
beforeEach(() => vi.useFakeTimers({ shouldAdvanceTime: true }));
afterEach(() => vi.useRealTimers());

test("the_running_branch_lights_and_steps_back", async () => {
  const { engine, session } = await connect();
  render(panel(session));
  await waitFor(() => expect(lit()).toEqual(["pick", "eating"]));
  expect(screen.getByText("Pup 1")).toBeTruthy();
  expect(await screen.findByText("Player")).toBeTruthy();
  fireEvent.click(screen.getByText("‹ Back"));
  expect(await screen.findByText(/moment 2 of 3/)).toBeTruthy();
  expect(engine.called("sim.pause")).toHaveLength(1);
  expect(lit()).toEqual(["pick", "hiding"]);
  expect(screen.getByText("0.5")).toBeTruthy();
  // Looking back asks for nothing more.
  const asked = engine.called("ai.history").length;
  await act(async () => vi.advanceTimersByTimeAsync(500));
  expect(engine.called("ai.history")).toHaveLength(asked);
  fireEvent.click(screen.getByText("‹ Back"));
  expect((screen.getByText("‹ Back") as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByText("Now"));
  await waitFor(() => expect(lit()).toEqual(["pick", "eating"]));
});

test("only_the_watched_actor_is_asked_for_and_only_while_the_tab_shows", async () => {
  const { engine, session } = await connect();
  const { rerender } = render(panel(session, false));
  await act(async () => vi.advanceTimersByTimeAsync(1000));
  expect(engine.called("ai.history")).toEqual([]);
  rerender(panel(session, true, "a2"));
  await waitFor(() => expect(lit()).toEqual(["pick", "eating"]));
  const before = engine.called("ai.history").length;
  await act(async () => vi.advanceTimersByTimeAsync(1000));
  const asked = engine.called("ai.history");
  expect(asked.length - before).toBeLessThanOrEqual(10);
  expect(new Set(asked.map((p) => p["entity"]))).toEqual(new Set(["a2"]));
  rerender(panel(session, false, "a2"));
  const until = engine.called("ai.history").length;
  await act(async () => vi.advanceTimersByTimeAsync(500));
  expect(engine.called("ai.history").length).toBeLessThanOrEqual(until + 1);
});

test("a_brain_changed_before_it_was_seen_running_says_to_apply", async () => {
  const { session } = await connect({ "ai.brain_read": () => reading({ play: "older" }) });
  render(panel(session));
  expect(await screen.findByText(/Press Apply to watch it/)).toBeTruthy();
  expect(lit()).toEqual([]);
});

test("an_actor_that_goes_is_said_to_be_gone_not_swapped", async () => {
  let rows = ACTORS;
  const { session } = await connect({ "query.run": () => ({ rows }) });
  render(panel(session));
  await waitFor(() => expect(lit()).toEqual(["pick", "eating"]));
  rows = ACTORS.slice(1);
  await act(async () => vi.advanceTimersByTimeAsync(1100));
  expect(await screen.findByText(/Gone, or it has another brain/)).toBeTruthy();
  expect((screen.getByLabelText("Actor watched") as HTMLSelectElement).value).toBe("a1");
});

test("a_body_part_picked_in_the_game_leads_to_its_actor", async () => {
  const parts: Record<string, object> = {
    nose: { Name: "Nose", Parent: "body" },
    body: { Parent: "a2" },
    a2: { Name: "Pup", "ai.Brain": { tree: "ai/pup.graph.ron" } },
    rock: { Name: "Rock" },
  };
  const { session } = await connect({
    "entity.get": (p) => ({ id: p["id"], components: parts[String(p["id"])] ?? {} }),
  });
  const { result, rerender } = renderHook(({ picked }: { picked: string }) => useActorOf(session, picked), {
    initialProps: { picked: "nose" },
  });
  await waitFor(() => expect(result.current).toEqual({ id: "a2", name: "Pup", tree: "ai/pup.graph.ron" }));
  rerender({ picked: "rock" });
  expect(result.current).toBeUndefined();
  await act(async () => vi.advanceTimersByTimeAsync(50));
  expect(result.current).toBeUndefined();
});
