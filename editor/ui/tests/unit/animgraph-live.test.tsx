// The Animation Blueprint's live preview (M20 20.14, ADR-0422): the time, triggers and restarts each
// call carries, the values the Anim Preview Editor sends and saves, the report drawn on the cards and
// states, clips dragged from the Asset Browser, and the loop holding one call in flight.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";

import { CLIP_DRAG } from "../../src/anim/AssetBrowser";
import { EngineClient } from "../../src/api/client";
import { AnimGraphEditor } from "../../src/animgraph/AnimGraphEditor";
import { sliderRange } from "../../src/animgraph/AnimPreviewEditor";
import type { AnimGraph } from "../../src/animgraph/graphModel";
import {
  defaultsEdits,
  inputsOf,
  liveOf,
  LivePlayer,
  MAX_STEP,
  valueOf,
  wireWidth,
} from "../../src/animgraph/livePreview";
import { EditorSession } from "../../src/engine/session";
import { FakeEngine, oneEntity, SILENT } from "./support/engine";

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;

/** Animation frames run when the test says (`frames.run()`), not on their own. */
const frames = {
  waiting: [] as FrameRequestCallback[],
  run() {
    const now = this.waiting;
    this.waiting = [];
    for (const f of now) f(0);
  },
};

beforeEach(() => {
  localStorage.clear();
  frames.waiting = [];
  vi.stubGlobal("requestAnimationFrame", (f: FrameRequestCallback) => {
    frames.waiting.push(f);
    return frames.waiting.length;
  });
  vi.stubGlobal("cancelAnimationFrame", () => undefined);
});

const PATH = "assets/anim/hero.animgraph.ron";
const WALK = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";
const IDLE = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/idle";
const PNG = { mime_type: "image/png", data_base64: "AAAA" };

const hero = (): AnimGraph => ({
  parameters: { speed: { Float: 0 }, moving: { Bool: false }, jump: "Trigger", gait: { Int: 1 } },
  nodes: {
    idle: { Clip: { clip: IDLE } },
    walk: { Clip: { clip: WALK } },
    loco: {
      StateMachine: {
        states: { Idle: "idle", Walk: "walk" },
        start: "Idle",
        transitions: [{ from: "Idle", to: "Walk", advance: "Auto", condition: "moving" }],
      },
    },
  },
  root: "loco",
  layout: {},
});

/** A report: Walk playing, cross-fading in from Idle over transition 0. */
const REPORT = {
  graph: PATH,
  parameters: [],
  nodes: [
    {
      name: "loco",
      kind: "StateMachine",
      active: true,
      current: "Walk",
      previous: "Idle",
      via: 0,
      progress: 0.4,
      fade: 0.4,
      fading_out: false,
      fires: 0,
      expressions: [],
    },
  ],
};

test("the_player_measures_time_between_calls_and_carries_triggers_once", () => {
  let now = 1000;
  const p = new LivePlayer(() => now);
  // The first call starts the graph over and advances nothing.
  expect(p.take(true, 1)).toEqual({ advance: 0, fire: [], reset: true });
  now += 100;
  p.fire("jump");
  expect(p.take(true, 1)).toEqual({ advance: expect.closeTo(0.1, 6), fire: ["jump"], reset: false });
  now += 100;
  expect(p.take(true, 0.5)).toMatchObject({ advance: expect.closeTo(0.05, 6), fire: [] });
  // A stall advances at most a step; paused, nothing; resuming, nothing for the paused time.
  now += 60_000;
  expect(p.take(true, 1).advance).toBe(MAX_STEP);
  now += 100;
  expect(p.take(false, 1).advance).toBe(0);
  now += 5_000;
  expect(p.take(true, 1).advance).toBe(0);
  // Restart: reset once, and the triggers fired before it are dropped.
  p.fire("jump");
  p.restart();
  expect(p.take(true, 1)).toEqual({ advance: 0, fire: [], reset: true });
  // A clock running backwards never advances backwards.
  now -= 500;
  expect(p.take(true, 1).advance).toBe(0);
});

test("preview_values_fall_back_to_defaults_and_apply_to_defaults_saves_only_changes", () => {
  const g = hero();
  // Wrong kinds and non-finite numbers read as the default; Ints round.
  expect(valueOf({ Float: 2 }, true)).toBe(2);
  expect(valueOf({ Float: 2 }, Number.NaN)).toBe(2);
  expect(valueOf({ Int: 1 }, 2.6)).toBe(3);
  expect(valueOf({ Bool: false }, 1)).toBe(false);
  expect(valueOf("Trigger", true)).toBeUndefined();
  expect(inputsOf(g, { speed: 0.75, moving: true })).toEqual({
    floats: { speed: 0.75 },
    ints: { gait: 1 },
    bools: { moving: true },
  });
  expect(defaultsEdits(g, {})).toEqual([]);
  expect(defaultsEdits(g, { speed: 0.75, gait: 1, jump: true, ghost: 3 })).toEqual([
    { SetParameter: { name: "speed", value: { Float: 0.75 } } },
  ]);
  expect(defaultsEdits(g, { moving: true, gait: 4 })).toEqual([
    { SetParameter: { name: "moving", value: { Bool: true } } },
    { SetParameter: { name: "gait", value: { Int: 4 } } },
  ]);
  // Sliders hold their value; wires thicken with weight.
  expect(sliderRange(0, 0)).toEqual({ min: 0, max: 1 });
  expect(sliderRange(3.2, 0)).toEqual({ min: 0, max: 7 });
  expect(sliderRange(-2.5, 0)).toEqual({ min: -3, max: 1 });
  expect(wireWidth(undefined)).toBe(2);
  expect(wireWidth(0)).toBeLessThan(wireWidth(0.5));
  expect(wireWidth(1)).toBe(wireWidth(7));
  expect(liveOf({})).toEqual({ weights: {}, nodes: {} });
  expect(liveOf({ weights: { idle: 1 }, report: REPORT }).nodes["loco"]?.current).toBe("Walk");
});

/** The editor on a fake engine; `stuck`: the first preview never comes back. */
async function setup(options: { stuck?: boolean } = {}) {
  const graph = hero();
  const applied: unknown[][] = [];
  const previews: Record<string, unknown>[] = [];
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "animgraph.read": () => ({ graph, ok: true, diagnostics: [] }),
    "animgraph.apply": (p) => {
      applied.push(p["edits"] as unknown[]);
      return { written: true, ok: true, diagnostics: [] };
    },
    "animgraph.preview": (p) => {
      previews.push(p);
      const result = {
        image: PNG,
        width: 4,
        height: 4,
        joints: [],
        stats: {},
        mesh: "asset:m",
        time: 1.25,
        steps: 1,
        events: [],
        weights: { loco: 1, walk: 0.4, idle: 0.6 },
        report: REPORT,
      };
      return options.stuck === true && previews.length === 1 ? SILENT : result;
    },
    "anim.clips": () => ({
      clips: [
        { name: "walk", clip: WALK, kind: "imported", file: "m.glb", frames: 48, rate: 30, matched: [], unmatched: [] },
      ],
    }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  render(<AnimGraphEditor session={session} path={PATH} shown />);
  await screen.findByRole("toolbar", { name: "Animation Blueprint toolbar" });
  return { applied, previews };
}

test("the_anim_preview_editor_drives_the_preview_and_saves_defaults", async () => {
  const { applied, previews } = await setup();
  await waitFor(() => expect(previews.length).toBeGreaterThan(0));
  expect(previews[0]).toMatchObject({ reset: true, advance: 0, floats: { speed: 0 }, bools: { moving: false } });
  const panel = screen.getByRole("tabpanel", { name: "Anim Preview Editor" });
  await waitFor(() => expect(within(panel).getByLabelText("Preview time").textContent).toBe("1.25 s"));
  // A slider sets the value the next call sends; nothing is saved.
  fireEvent.change(within(panel).getByLabelText("speed slider"), { target: { value: "0.5" } });
  await act(async () => frames.run());
  await waitFor(() => expect(previews.at(-1)).toMatchObject({ floats: { speed: 0.5 }, reset: false }));
  fireEvent.click(within(panel).getByLabelText("moving"));
  fireEvent.change(within(panel).getByLabelText("gait"), { target: { value: "3" } });
  await act(async () => frames.run());
  await waitFor(() => expect(previews.at(-1)).toMatchObject({ bools: { moving: true }, ints: { gait: 3 } }));
  expect(applied).toHaveLength(0);
  // Fire goes with exactly one call.
  fireEvent.click(within(panel).getByRole("button", { name: "Fire jump" }));
  await act(async () => frames.run());
  const fired = () => previews.filter((p) => (p["fire"] as string[] | undefined)?.includes("jump")).length;
  await waitFor(() => expect(fired()).toBe(1));
  for (let i = 0; i < 3; i++) await act(async () => frames.run());
  expect(fired()).toBe(1);
  // Apply to Defaults: one apply, the changed values.
  fireEvent.click(within(panel).getByRole("button", { name: "Apply to Defaults" }));
  await waitFor(() => expect(applied).toHaveLength(1));
  expect(applied[0]).toEqual([
    { SetParameter: { name: "speed", value: { Float: 0.5 } } },
    { SetParameter: { name: "moving", value: { Bool: true } } },
    { SetParameter: { name: "gait", value: { Int: 3 } } },
  ]);
  // Paused, calls advance nothing; Restart starts over at the defaults.
  fireEvent.click(within(panel).getByRole("button", { name: "Pause" }));
  await waitFor(() => expect(previews.at(-1)).toMatchObject({ advance: 0 }));
  fireEvent.click(within(panel).getByRole("button", { name: "Restart" }));
  await waitFor(() => expect(previews.at(-1)).toMatchObject({ reset: true, floats: { speed: 0 }, advance: 0 }));
  expect(within(panel).getByRole("button", { name: "Apply to Defaults" })).toHaveProperty("disabled", true);
});

test("the_report_lights_the_active_state_and_weighs_the_cards", async () => {
  const { previews } = await setup();
  await waitFor(() => expect(previews.length).toBeGreaterThan(0));
  // The AnimGraph: the machine card at full weight.
  await waitFor(() => expect(screen.getByLabelText("loco weight").textContent).toBe("100%"));
  expect(screen.getByTestId("anim-card-loco").closest("[data-live]")?.getAttribute("data-live")).toBe("true");
  // The machine: Walk is playing, Idle fading out.
  const wrapper = document.querySelector('.react-flow__node[data-id="loco"]');
  await act(async () => {
    fireEvent.doubleClick(wrapper as Element);
  });
  await waitFor(() => expect(screen.getByTestId("state-Walk").getAttribute("data-live")).toBe("active"));
  expect(screen.getByTestId("state-Idle").getAttribute("data-live")).toBe("fading");
  // A state's graph weighs its own cards.
  fireEvent.click(within(screen.getByRole("listbox", { name: "Graphs" })).getByText("Idle"));
  await waitFor(() => expect(screen.getByLabelText("idle weight").textContent).toBe("60%"));
});

test("a_clip_dragged_from_the_asset_browser_carries_its_ref", async () => {
  await setup();
  fireEvent.click(screen.getByRole("tab", { name: "Asset Browser" }));
  const row = await screen.findByRole("option", { name: /walk/ });
  expect(row.getAttribute("draggable")).toBe("true");
  const data: Record<string, string> = {};
  const dataTransfer = { setData: (k: string, v: string) => (data[k] = v), effectAllowed: "" };
  fireEvent.dragStart(row, { dataTransfer });
  expect(data[CLIP_DRAG]).toBe(WALK);
});

test("the_live_loop_keeps_one_call_in_flight", async () => {
  const { previews } = await setup({ stuck: true });
  await waitFor(() => expect(previews).toHaveLength(1));
  // Frames pass while the first call is out: none is sent.
  for (let i = 0; i < 30; i++) await act(async () => frames.run());
  expect(previews).toHaveLength(1);
});

test("a_quick_engine_gets_at_most_one_call_a_frame", async () => {
  const { previews } = await setup();
  await waitFor(() => expect(previews.length).toBeGreaterThan(0));
  const before = previews.length;
  for (let i = 0; i < 20; i++) await act(async () => frames.run());
  expect(previews.length - before).toBeLessThanOrEqual(20);
  expect(previews.length - before).toBeGreaterThan(10);
});
