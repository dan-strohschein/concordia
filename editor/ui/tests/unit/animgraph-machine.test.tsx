// State machines in the Animation Blueprint editor (M20 20.13, ADR-0422): what each graph shows (a
// state's nodes live in its own graph), the edits a gesture makes (transitions, the start, a state
// and its nodes removed, positions pinned before an add), the arrows' geometry, and the tab: a
// machine opens on a double-click, states and transitions show their Details, and a transition's
// expression is checked against the engine as it is typed.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { AnimGraphEditor } from "../../src/animgraph/AnimGraphEditor";
import { type AnimGraph, connectEdits, OUTPUT, pinEdits, toGraph, unplugEdits } from "../../src/animgraph/graphModel";
import { CHECK_DELAY_MS, describe as describeFault } from "../../src/animgraph/MachineDetails";
import {
  ENTRY,
  freshState,
  linkEdits,
  machineLayout,
  machineOf,
  pinStateEdits,
  poseView,
  removeStateEdits,
  removeTransitionEdits,
  ruleOf,
  scopeExists,
  stateKey,
  tidyMachineEdits,
  toMachineGraph,
  TOP,
  visible,
} from "../../src/animgraph/machineModel";
import { freeSpot } from "../../src/animgraph/PoseCanvas";
import { arrowEnds } from "../../src/animgraph/TransitionEdge";
import { EditorSession } from "../../src/engine/session";
import { FakeEngine, oneEntity } from "./support/engine";

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("requestAnimationFrame", () => 0);
});
afterEach(() => vi.useRealTimers());

const PATH = "assets/anim/hero.animgraph.ron";
const WALK = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";
const IDLE = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/idle";
const PNG = { mime_type: "image/png", data_base64: "AAAA" };
const LOCO = "locomotion";

/** Idle ⇄ Walk by `speed`; Walk plays a blend of two players; `spare` is played by nothing. */
const hero = (): AnimGraph => ({
  parameters: { speed: { Float: 0 }, moving: { Bool: false }, jump: "Trigger", gait: { Int: 0 } },
  nodes: {
    idle: { Clip: { clip: IDLE } },
    walk: { Clip: { clip: WALK } },
    jog: { Clip: { clip: WALK } },
    stride: { Blend2: { a: "walk", b: "jog", amount: "speed" } },
    spare: { Clip: { clip: WALK } },
    [LOCO]: {
      StateMachine: {
        states: { Idle: "idle", Walk: "stride" },
        start: "Idle",
        transitions: [
          { from: "Idle", to: "Walk", advance: "Auto", expression: "speed > 0.5" },
          { from: "Walk", to: "Idle", advance: "Auto", condition: "moving" },
          { from: "Idle", to: "Walk" },
        ],
      },
    },
  },
  root: LOCO,
  layout: { [stateKey(LOCO, "Walk")]: [500, 200] },
});

test("each_graph_shows_its_own_nodes_and_a_state_s_output_is_its_pin", () => {
  const g = hero();
  // The AnimGraph: the machine and the free node, not the states' nodes.
  expect([...visible(g, TOP)].sort()).toEqual([LOCO, "spare"].sort());
  const walk = { kind: "state", machine: LOCO, state: "Walk" } as const;
  expect([...visible(g, walk)].sort()).toEqual(["jog", "spare", "stride", "walk"].sort());
  const view = poseView(g, walk);
  expect(view).toMatchObject({
    output: "stride",
    slot: { node: LOCO, pin: "states/Walk" },
    label: "Output Animation Pose",
  });
  const { nodes, edges } = toGraph(g, [], {}, view);
  expect(nodes.find((n) => n.id === OUTPUT)?.data.name).toBe("Output Animation Pose");
  expect(edges.map((e) => e.id)).toContain("stride->output::pose");
  expect(nodes.map((n) => n.id)).not.toContain("idle");
  // Wiring into a state's output plugs the machine's pin; a loop and a second state's pose are refused.
  expect(connectEdits(g, "spare", OUTPUT, "pose", view)).toEqual({
    edits: [{ Connect: { node: LOCO, pin: "states/Walk", child: "spare" } }],
  });
  expect(connectEdits(g, "stride", OUTPUT, "pose", view)).toEqual({ edits: [] });
  expect(connectEdits(g, LOCO, OUTPUT, "pose", view)).toHaveProperty("refused");
  expect(connectEdits(g, "idle", OUTPUT, "pose", view)).toEqual({
    refused: "idle is already a state's pose: a node plays in one place.",
  });
  // A node played inside the state moves to the output (unplugged where it was).
  expect(connectEdits(g, "walk", OUTPUT, "pose", view)).toEqual({
    edits: [
      { Connect: { node: "stride", pin: "a", child: null } },
      { Connect: { node: LOCO, pin: "states/Walk", child: "walk" } },
    ],
  });
  expect(unplugEdits(g, OUTPUT, "pose", view)).toEqual([{ Connect: { node: LOCO, pin: "states/Walk", child: null } }]);
  expect(unplugEdits(g, OUTPUT, "pose", poseView(g, TOP))).toEqual([]);
  // A scope a rename took away no longer exists.
  expect(scopeExists(g, walk)).toBe(true);
  expect(scopeExists(g, { kind: "state", machine: LOCO, state: "Run" })).toBe(false);
  expect(scopeExists(g, { kind: "machine", machine: "spare" })).toBe(false);
});

test("wires_in_a_machine_make_transitions_or_a_new_start", () => {
  const g = hero();
  expect(linkEdits(g, LOCO, "Walk", "Idle")).toEqual({
    edits: [{ AddTransition: { machine: LOCO, transition: { from: "Walk", to: "Idle" } } }],
  });
  expect(linkEdits(g, LOCO, ENTRY, "Walk")).toEqual({ edits: [{ SetStart: { machine: LOCO, state: "Walk" } }] });
  expect(linkEdits(g, LOCO, ENTRY, "Idle")).toEqual({ edits: [] });
  expect(linkEdits(g, LOCO, "Idle", "Idle")).toEqual({ refused: "A transition goes from one state to another." });
  expect(linkEdits(g, LOCO, "Idle", "Run")).toHaveProperty("refused");
  expect(linkEdits(g, "spare", "Idle", "Walk")).toHaveProperty("refused");
  // Removing several transitions goes highest index first, each once.
  expect(removeTransitionEdits(LOCO, [0, 2, 0])).toEqual([
    { RemoveTransition: { machine: LOCO, index: 2 } },
    { RemoveTransition: { machine: LOCO, index: 0 } },
  ]);
  // A state goes with the nodes it plays.
  expect(removeStateEdits(g, LOCO, "Walk")).toEqual([
    { RemoveState: { machine: LOCO, state: "Walk" } },
    { RemoveNode: { name: "stride" } },
    { RemoveNode: { name: "walk" } },
    { RemoveNode: { name: "jog" } },
  ]);
  expect(removeStateEdits(g, LOCO, "Run")).toEqual([]);
  const m = machineOf(g, LOCO);
  expect(m === undefined ? "" : freshState(m)).toBe("State");
  expect(m === undefined ? "" : freshState(m, "Idle")).toBe("Idle_2");
});

test("the_machine_graph_has_entry_states_and_lanes_of_arrows", () => {
  const g = hero();
  const { nodes, edges } = toMachineGraph(g, LOCO, [
    { message: 'node "locomotion": transition 1: no such condition', node: LOCO, transition: 1 },
    { message: 'node "locomotion": state "Idle" is not reachable from the start "Walk"', node: LOCO },
  ]);
  expect(nodes.map((n) => n.id)).toEqual([ENTRY, "Idle", "Walk"]);
  expect(nodes.find((n) => n.id === "Idle")?.data).toMatchObject({ start: true, node: "idle" });
  expect(nodes.find((n) => n.id === "Idle")?.data.problems).toHaveLength(1);
  expect(nodes.find((n) => n.id === "Walk")?.data.problems).toEqual([
    'node "locomotion": transition 1: no such condition',
  ]);
  expect(edges.map((e) => [e.id, e.source, e.target, e.data?.lane])).toEqual([
    [`${ENTRY}->Idle`, ENTRY, "Idle", 0],
    ["t0", "Idle", "Walk", 0],
    ["t1", "Walk", "Idle", 0],
    ["t2", "Idle", "Walk", 1],
  ]);
  expect(edges.find((e) => e.id === "t1")?.data).toMatchObject({ problem: true, rule: "moving" });
  // Layout: saved states stay; Entry sits left of a saved start; Tidy and pinning are one edit per state.
  const at = machineLayout(g, LOCO);
  expect(at["Walk"]).toEqual({ x: 500, y: 200 });
  expect(at[ENTRY]?.x).toBeLessThan(at["Idle"]?.x ?? -Infinity);
  expect(machineLayout(g, LOCO)).toEqual(at);
  expect(tidyMachineEdits(g, LOCO)).toHaveLength(2);
  expect(pinStateEdits(g, LOCO)).toEqual([
    {
      SetPosition: { node: LOCO, state: "Idle", at: [Math.round(at["Idle"]?.x ?? 0), Math.round(at["Idle"]?.y ?? 0)] },
    },
  ]);
  const pinned = machineLayout({ ...g, layout: { ...g.layout, [stateKey(LOCO, "Idle")]: [10, 20] } }, LOCO);
  expect(pinned[ENTRY]).toEqual({ x: -140, y: 30 });
  // The AnimGraph's unplaced cards pin the same way.
  expect(
    pinEdits(g, poseView(g, TOP))
      .map((e) => ("SetPosition" in e ? e.SetPosition.node : ""))
      .sort(),
  ).toEqual([LOCO, "spare"]);
});

test("rules_read_in_a_few_words", () => {
  expect(ruleOf({ from: "a", to: "b" })).toBe("travel only");
  expect(ruleOf({ from: "a", to: "b", advance: "Disabled", condition: "x" })).toBe("disabled");
  expect(ruleOf({ from: "a", to: "b", advance: "Auto" })).toBe("always");
  expect(
    ruleOf({ from: "a", to: "b", advance: "Auto", condition: "moving", expression: "speed > 1", switch: "AtEnd" }),
  ).toBe("moving · speed > 1 · at end");
  expect(
    describeFault({
      message:
        'node "locomotion": transition 2: expression column 8: expected a value, found the end of the expression',
      node: LOCO,
      transition: 2,
      column: 8,
    }),
  ).toBe("Column 8: expected a value, found the end of the expression");
  expect(describeFault({ message: "plain", node: LOCO })).toBe("plain");
});

test("arrows_leave_and_meet_the_state_edges_and_opposite_arrows_sit_apart", () => {
  const a = { c: { x: 0, y: 0 }, w: 50, h: 20 };
  const b = { c: { x: 300, y: 0 }, w: 50, h: 20 };
  const there = arrowEnds(a, b, 0);
  const back = arrowEnds(b, a, 0);
  expect(there.a.x).toBeCloseTo(50);
  expect(there.b.x).toBeCloseTo(250);
  // The same lane on opposite arrows lands on opposite sides of the line between the states.
  expect(Math.sign(there.a.y)).toBe(-Math.sign(back.a.y));
  expect(Math.abs(arrowEnds(a, b, 1).a.y)).toBeGreaterThan(Math.abs(there.a.y));
  expect(arrowEnds(a, b, -1).a.y).toBeCloseTo(0);
  // A new card goes below whatever it would cover.
  expect(freeSpot({ x: 0, y: 0 }, [])).toEqual({ x: 0, y: 0 });
  expect(freeSpot({ x: 0, y: 0 }, [{ x: 10, y: 10, w: 100, h: 50 }])).toEqual({ x: 0, y: 76 });
  expect(freeSpot({ x: 0, y: 0 }, [{ x: 10, y: 10, w: 100, h: 50 }], 80)).toEqual({ x: 0, y: 140 });
});

test("large_machines_lay_out_quickly", () => {
  const states = Object.fromEntries(Array.from({ length: 150 }, (_, i) => [`S${i}`, `n${i}`]));
  const nodes = Object.fromEntries(Array.from({ length: 150 }, (_, i) => [`n${i}`, { Clip: { clip: WALK } }]));
  const transitions = Array.from({ length: 300 }, (_, i) => ({ from: `S${i % 150}`, to: `S${(i * 7 + 1) % 150}` }));
  const g: AnimGraph = {
    parameters: {},
    nodes: { ...nodes, big: { StateMachine: { states, start: "S0", transitions } } },
    root: "big",
    layout: {},
  };
  const t0 = performance.now();
  const parts = toMachineGraph(g, "big", []);
  const shown = visible(g, TOP);
  const elapsed = performance.now() - t0;
  expect(parts.nodes).toHaveLength(151);
  expect(parts.edges).toHaveLength(301);
  expect([...shown]).toEqual(["big"]);
  // dagre over 150 states and 300 arrows, plus the visibility walk: well under a frame budget of a few.
  expect(elapsed).toBeLessThan(500);
});

/** The editor on a fake engine holding `start`; `applied` collects each apply call's edits. */
async function setup(start: AnimGraph = hero()) {
  const graph = structuredClone(start);
  const applied: unknown[][] = [];
  const validated: string[] = [];
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "animgraph.read": () => ({ graph, ok: true, diagnostics: [] }),
    "animgraph.apply": (p) => {
      applied.push(p["edits"] as unknown[]);
      return { written: true, ok: true, diagnostics: [] };
    },
    "animgraph.validate": (p) => {
      const g = p["graph"] as AnimGraph;
      const m = machineOf(g, LOCO);
      const index = m?.transitions.findIndex((t) => (t.expression ?? "").endsWith(">")) ?? -1;
      validated.push(m?.transitions.map((t) => t.expression ?? "").join("|") ?? "");
      if (index < 0) return { ok: true, diagnostics: [] };
      return {
        ok: false,
        diagnostics: [
          {
            message: `node "locomotion": transition ${index}: expression column 8: expected a value, found the end of the expression`,
            node: LOCO,
            transition: index,
            column: 8,
          },
        ],
      };
    },
    "animgraph.preview": () => ({
      image: PNG,
      width: 4,
      height: 4,
      joints: [],
      stats: {},
      mesh: "asset:m",
      time: 0,
      steps: 1,
    }),
    "anim.clips": () => ({
      clips: [{ name: "walk", clip: WALK, kind: "imported", file: "m.glb", frames: 48, rate: 30 }],
    }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  render(<AnimGraphEditor session={session} path={PATH} shown />);
  await screen.findByRole("toolbar", { name: "Animation Blueprint toolbar" });
  return { applied, validated };
}

/** Double-clicks a React Flow node (by the id its wrapper carries). */
async function openNode(id: string) {
  const wrapper = document.querySelector(`.react-flow__node[data-id="${id}"]`);
  if (wrapper === null) throw new Error(`no node ${id}`);
  await act(async () => {
    fireEvent.doubleClick(wrapper);
  });
}

test("a_machine_opens_from_its_card_and_my_blueprint_lists_its_states", async () => {
  const { applied } = await setup();
  await screen.findByTestId(`anim-card-${LOCO}`);
  expect(screen.queryByTestId("anim-card-idle")).toBeNull();
  const graphs = screen.getByRole("listbox", { name: "Graphs" });
  expect(
    within(graphs)
      .getAllByRole("option")
      .map((o) => o.textContent),
  ).toEqual(["AnimGraph", LOCO, "Idle", "Walk"]);
  await openNode(LOCO);
  expect(screen.getByRole("navigation", { name: "Breadcrumbs" }).textContent).toBe(
    `hero.animgraph.ron›AnimGraph›${LOCO}`,
  );
  const machine = screen.getByLabelText(`State machine ${LOCO}`);
  expect(within(machine).getByTestId("state-Idle")).toBeTruthy();
  expect(within(machine).getByTestId("state-Entry")).toBeTruthy();
  // The machine's palette has one item: a state, added clear of the others, with the rest pinned first.
  const palette = within(screen.getByRole("listbox", { name: "Anim nodes" })).getAllByRole("option");
  expect(palette.map((o) => o.textContent)).toEqual(["State"]);
  fireEvent.click(palette[0] as HTMLElement);
  await waitFor(() => expect(applied).toHaveLength(1));
  const edits = applied[0] as Record<string, unknown>[];
  expect(edits[0]).toMatchObject({ SetPosition: { node: LOCO, state: "Idle" } });
  expect(edits.at(-1)).toMatchObject({ AddState: { machine: LOCO, state: "State", node: null } });

  // A state from My Blueprint: its graph, with the Output Animation Pose.
  fireEvent.click(within(graphs).getByText("Walk"));
  expect(screen.getByRole("navigation", { name: "Breadcrumbs" }).textContent).toBe(
    `hero.animgraph.ron›AnimGraph›${LOCO}›Walk`,
  );
  expect(await screen.findByTestId("anim-card-Output Animation Pose")).toBeTruthy();
  expect(screen.getByTestId("anim-card-stride")).toBeTruthy();
  // Back up the breadcrumbs.
  fireEvent.click(within(screen.getByRole("navigation", { name: "Breadcrumbs" })).getByText("AnimGraph"));
  expect(await screen.findByTestId(`anim-card-${LOCO}`)).toBeTruthy();
});

test("state_details_rename_set_the_start_and_delete_with_its_nodes", async () => {
  const { applied } = await setup();
  await openNode(LOCO);
  fireEvent.click(screen.getByTestId("state-Walk"));
  const details = await screen.findByLabelText("State Walk");
  expect(within(details).getByText("stride")).toBeTruthy();
  expect(within(within(details).getByRole("listbox", { name: "Transitions out" })).getByText("→ Idle")).toBeTruthy();
  fireEvent.click(within(details).getByLabelText("Start State"));
  await waitFor(() => expect(applied).toHaveLength(1));
  expect(applied[0]).toEqual([{ SetStart: { machine: LOCO, state: "Walk" } }]);
  fireEvent.click(within(details).getByRole("button", { name: "Delete" }));
  await waitFor(() => expect(applied).toHaveLength(2));
  expect(applied[1]).toEqual(removeStateEdits(hero(), LOCO, "Walk"));
  const name = within(details).getByLabelText("State Name");
  fireEvent.change(name, { target: { value: "Run" } });
  fireEvent.blur(name);
  await waitFor(() => expect(applied).toHaveLength(3));
  expect(applied[2]).toEqual([{ RenameState: { machine: LOCO, state: "Walk", to: "Run" } }]);
});

test("a_transition_s_details_check_its_expression_as_it_is_typed", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const { applied, validated } = await setup();
  await openNode(LOCO);
  // (jsdom measures nothing, so React Flow draws no arrows: pick it from the state's list.)
  fireEvent.click(screen.getByTestId("state-Idle"));
  const out = await screen.findByRole("listbox", { name: "Transitions out" });
  fireEvent.click(within(out).getAllByText("→ Walk")[0] as HTMLElement);
  const details = await screen.findByLabelText("Transition Idle to Walk");
  // The condition picks only Bool and Trigger variables; Unreal's words label the schema's fields.
  const condition = within(details).getByLabelText("Condition") as HTMLSelectElement;
  expect([...condition.options].map((o) => o.value)).toEqual(["", "jump", "moving"]);
  expect(within(details).getByText("Crossfade Duration")).toBeTruthy();
  expect(within(details).getByText("Priority Order")).toBeTruthy();
  fireEvent.change(condition, { target: { value: "moving" } });
  await waitFor(() => expect(applied).toHaveLength(1));
  expect(applied[0]).toEqual([
    {
      SetTransition: {
        machine: LOCO,
        index: 0,
        transition: { from: "Idle", to: "Walk", advance: "Auto", expression: "speed > 0.5", condition: "moving" },
      },
    },
  ]);
  // Typing: checked once typing rests, against the graph with the draft in place; nothing saved yet.
  const expression = within(details).getByLabelText("Expression", { exact: true });
  const check = within(details).getByRole("status", { name: "Expression check" });
  fireEvent.change(expression, { target: { value: "speed >" } });
  expect(check.textContent).toBe("Checking…");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(CHECK_DELAY_MS + 10);
  });
  await waitFor(() => expect(check.textContent).toBe("Column 8: expected a value, found the end of the expression"));
  expect(validated.at(-1)).toBe("speed >||");
  fireEvent.change(expression, { target: { value: "speed > 2" } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(CHECK_DELAY_MS + 10);
  });
  await waitFor(() => expect(check.textContent).toBe("✓ Valid"));
  expect(applied).toHaveLength(1);
  fireEvent.keyDown(expression, { key: "Enter" });
  await waitFor(() => expect(applied).toHaveLength(2));
  expect(applied[1]).toEqual([
    {
      SetTransition: {
        machine: LOCO,
        index: 0,
        transition: { from: "Idle", to: "Walk", advance: "Auto", expression: "speed > 2" },
      },
    },
  ]);
  fireEvent.click(within(details).getByRole("button", { name: "Delete" }));
  await waitFor(() => expect(applied).toHaveLength(3));
  expect(applied[2]).toEqual([{ RemoveTransition: { machine: LOCO, index: 0 } }]);
});

test("an_empty_state_s_first_node_becomes_its_pose", async () => {
  const g = hero();
  const machine = g.nodes[LOCO];
  if (machine === undefined || !("StateMachine" in machine)) throw new Error("fixture");
  machine.StateMachine.states = { ...machine.StateMachine.states, Jump: "" };
  const { applied } = await setup(g);
  fireEvent.click(within(screen.getByRole("listbox", { name: "Graphs" })).getByText("Jump"));
  expect(await screen.findByTestId("anim-card-Output Animation Pose")).toBeTruthy();
  fireEvent.click(within(screen.getByRole("listbox", { name: "Anim nodes" })).getByText("Sequence Player"));
  await waitFor(() => expect(applied).toHaveLength(1));
  const edits = applied[0] as Record<string, Record<string, unknown>>[];
  expect(edits.at(-2)).toMatchObject({ AddNode: { name: "walk_2", node: { Clip: { clip: WALK } } } });
  expect(edits.at(-1)).toEqual({ Connect: { node: LOCO, pin: "states/Jump", child: "walk_2" } });
});
