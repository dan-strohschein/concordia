// The Animation Blueprint editor (M20 20.12, ADR-0422): the AnimGraph model's cards, wires and
// edits (loops and doubly played nodes refused, a played node moved, layout kept), the Compile
// status, and the tab: palette, connect, Details, My Blueprint's variables, Find and Tidy, each
// gesture one `animgraph.apply`.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { AnimGraphEditor } from "../../src/animgraph/AnimGraphEditor";
import { animGraphName, isAnimGraph } from "../../src/animgraph/files";
import {
  type AnimGraph,
  type AnimNode,
  childAt,
  compile,
  connectEdits,
  freshName,
  fromJson,
  layout,
  OUTPUT,
  pinEdits,
  parentOf,
  pins,
  plays,
  tidyEdits,
  toGraph,
  unplugEdits,
  wholeGraph,
} from "../../src/animgraph/graphModel";
import { EditorSession } from "../../src/engine/session";
import { INITIAL, openTab, tabId } from "../../src/workspace/tabs";
import { FakeEngine, oneEntity, RpcFailure } from "./support/engine";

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

const PATH = "assets/anim/hero.animgraph.ron";
const WALK = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";
const IDLE = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/idle";
const PNG = { mime_type: "image/png", data_base64: "AAAA" };

/** Idle and walk blended by `speed`, under a one-shot; `spare` is played by nothing. */
const hero = (): AnimGraph => ({
  parameters: { speed: { Float: 0 }, wave: "Trigger", gait: { Int: 0 } },
  nodes: {
    idle: { Clip: { clip: IDLE } },
    walk: { Clip: { clip: WALK } },
    move: { Blend2: { a: "idle", b: "walk", amount: "speed" } },
    top: { OneShot: { base: "move", shot: "", request: "wave" } },
    multi: { BlendN: { inputs: [], weights: [] } },
    spare: { Clip: { clip: WALK, looping: false } },
  },
  root: "top",
  layout: { idle: [-600, 0], move: [-300, 40] },
});

/** Node `name` of `g` (a test fixture's, so present). */
const nodeOf = (g: AnimGraph, name: string): AnimNode => g.nodes[name] ?? { Clip: { clip: "missing" } };
/** A laid-out position (NaN when missing, which fails any comparison). */
const posOf = (at: Record<string, { x: number; y: number }>, name: string) => at[name] ?? { x: NaN, y: NaN };

test("cards_and_wires_follow_the_graph_and_pins_follow_each_kind", () => {
  const g = hero();
  const { nodes, edges } = toGraph(g, []);
  expect(nodes.map((n) => n.id).sort()).toEqual([OUTPUT, "idle", "move", "multi", "spare", "top", "walk"].sort());
  expect(edges.map((e) => e.id).sort()).toEqual(
    ["top->output::pose", "move->top:base", "idle->move:a", "walk->move:b"].sort(),
  );
  expect(pins(nodeOf(g, "move"))).toEqual(["a", "b"]);
  expect(pins(nodeOf(g, "top"))).toEqual(["base", "shot"]);
  // A list ends with one free pin, where a new input plugs in.
  expect(pins(nodeOf(g, "multi"))).toEqual(["inputs/0"]);
  expect(pins({ Transition: { inputs: [{ node: "idle" }], select: "gait" } })).toEqual(["inputs/0", "inputs/1"]);
  expect(childAt({ Transition: { inputs: [{ node: "idle" }], select: "gait" } }, "inputs/0")).toBe("idle");
  expect(childAt(nodeOf(g, "top"), "shot")).toBeUndefined();
  // Unplayed nodes are loose; the compile status names them.
  const spare = nodes.find((n) => n.id === "spare");
  expect(spare?.data.loose).toBe(true);
  expect(nodes.find((n) => n.id === "walk")?.data.loose).toBe(false);
  expect(compile(g, []).status).toBe("warn");
  expect(compile(g, []).problems.join()).toContain("spare");
  expect(compile(g, [{ message: "boom", node: "top" }]).status).toBe("error");
  const played = Object.fromEntries(Object.entries(g.nodes).filter(([n]) => n !== "spare" && n !== "multi"));
  expect(compile({ ...g, nodes: played }, []).status).toBe("ok");
});

test("layout_keeps_saved_positions_and_lays_out_the_rest_the_same_every_time", () => {
  const g = hero();
  const at = layout(g);
  expect(at["idle"]).toEqual({ x: -600, y: 0 });
  expect(at["move"]).toEqual({ x: -300, y: 40 });
  expect(layout(g)).toEqual(at);
  // Right to left from the Output Pose: a child sits left of its parent.
  const fresh = layout({ ...g, layout: {} });
  expect(posOf(fresh, "top").x).toBeLessThan(posOf(fresh, OUTPUT).x);
  expect(posOf(fresh, "move").x).toBeLessThan(posOf(fresh, "top").x);
  // Tidy is one SetPosition per node, ignoring the saved ones.
  const tidy = tidyEdits(g);
  expect(tidy).toHaveLength(Object.keys(g.nodes).length);
  const idle = tidy.find((e) => "SetPosition" in e && e.SetPosition.node === "idle");
  expect(idle).toEqual({
    SetPosition: { node: "idle", at: [Math.round(posOf(fresh, "idle").x), Math.round(posOf(fresh, "idle").y)] },
  });
  // Positions round-trip through the engine's text as pairs.
  expect(fromJson({ nodes: {}, root: "", layout: { a: [1, 2] as unknown as never[] } }).layout).toEqual({ a: [1, 2] });
});

test("connecting_refuses_loops_and_moves_a_node_played_elsewhere", () => {
  const g = hero();
  expect(plays(g, "top", "walk")).toBe(true);
  expect(plays(g, "walk", "top")).toBe(false);
  // A loop: top already plays move.
  expect(connectEdits(g, "top", "move", "a")).toEqual({
    refused: "That wire would make a loop: top already plays move.",
  });
  expect(connectEdits(g, "move", "move", "a")).toHaveProperty("refused");
  expect(connectEdits(g, "idle", "move", "nope")).toEqual({ refused: "move has no input nope" });
  // A free node plugs straight in.
  expect(connectEdits(g, "spare", "top", "shot")).toEqual({
    edits: [{ Connect: { node: "top", pin: "shot", child: "spare" } }],
  });
  // A node played elsewhere moves: unplugged there first, in the same call.
  expect(parentOf(g, "walk")).toEqual({ node: "move", pin: "b" });
  expect(connectEdits(g, "walk", "top", "shot")).toEqual({
    edits: [
      { Connect: { node: "move", pin: "b", child: null } },
      { Connect: { node: "top", pin: "shot", child: "walk" } },
    ],
  });
  // Into a list's free pin; the Output Pose makes a node the root.
  expect(connectEdits(g, "spare", "multi", "inputs/0")).toEqual({
    edits: [{ Connect: { node: "multi", pin: "inputs/0", child: "spare" } }],
  });
  expect(connectEdits(g, "move", OUTPUT, "pose")).toEqual({
    edits: [{ Connect: { node: "top", pin: "base", child: null } }, { SetRoot: { name: "move" } }],
  });
  expect(connectEdits(g, "top", OUTPUT, "pose")).toEqual({ edits: [] });
  // A state's node stays a state.
  const machine: AnimGraph = {
    ...g,
    nodes: { ...g.nodes, sm: { StateMachine: { states: { Rest: "spare" }, start: "Rest" } } },
  };
  expect(parentOf(machine, "spare")).toEqual({ node: "sm", pin: "states/Rest" });
  expect(connectEdits(machine, "spare", "top", "shot")).toHaveProperty("refused");
  // Unplugging: a wire's input pin; the Output Pose can't be emptied.
  expect(unplugEdits(g, "move", "a")).toEqual([{ Connect: { node: "move", pin: "a", child: null } }]);
  expect(unplugEdits(g, "top", "shot")).toEqual([]);
  expect(unplugEdits(g, OUTPUT, "pose")).toEqual([]);
  expect(freshName(g, "Blend")).toBe("blend");
  expect(freshName({ ...g, nodes: { ...g.nodes, blend: nodeOf(g, "move") } }, "Blend")).toBe("blend_2");
  expect(freshName(g, "speed")).toBe("speed_2");
});

test("animgraph_files_open_as_their_own_tab", () => {
  expect(isAnimGraph(PATH)).toBe(true);
  expect(isAnimGraph("assets/anim/hero.clip.ron")).toBe(false);
  expect(isAnimGraph(".animgraph.ron")).toBe(false);
  expect(animGraphName(PATH)).toBe("hero");
  const w = openTab(INITIAL, { kind: "animgraph", path: PATH });
  expect(w.active).toBe(`animgraph:${PATH}`);
  expect(tabId({ kind: "animgraph", path: PATH })).toBe(`animgraph:${PATH}`);
  expect(openTab(w, { kind: "animgraph", path: PATH }).tabs).toHaveLength(2);
  expect(openTab(INITIAL, { kind: "animgraph", path: "notes.txt" })).toBe(INITIAL);
});

/** The editor on a fake engine holding `graph`; `applied` collects each apply call's edits. */
async function setup(start: AnimGraph = hero(), diagnostics: unknown[] = []) {
  let graph = structuredClone(start);
  const applied: unknown[][] = [];
  const previews: Record<string, unknown>[] = [];
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "animgraph.read": () => ({ graph, ok: diagnostics.length === 0, diagnostics }),
    "animgraph.apply": (p) => {
      const edits = p["edits"] as unknown[];
      if (JSON.stringify(edits).includes("refuse_me")) throw new RpcFailure(-32602, "no such node refuse_me");
      applied.push(edits);
      for (const e of edits as Record<string, Record<string, unknown>>[]) {
        if (e["SetParameter"] !== undefined) {
          const { name, value } = e["SetParameter"] as { name: string; value: unknown };
          graph = { ...graph, parameters: { ...graph.parameters, [name]: value as never } };
        }
      }
      return { written: true, ok: true, diagnostics: [] };
    },
    "animgraph.preview": (p) => {
      previews.push(p);
      return { image: PNG, width: 4, height: 4, joints: [], stats: {}, mesh: "asset:m", time: 0, steps: 1 };
    },
    "anim.clips": () => ({
      clips: [
        { name: "walk", clip: WALK, kind: "imported", file: "m.glb", frames: 48, rate: 30 },
        { name: "idle", clip: IDLE, kind: "imported", file: "m.glb", frames: 60, rate: 30 },
      ],
    }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  render(<AnimGraphEditor session={session} path={PATH} shown />);
  await screen.findByRole("toolbar", { name: "Animation Blueprint toolbar" });
  return { engine, applied, previews, setGraph: (g: AnimGraph) => (graph = g) };
}

test("the_tab_shows_unreal_s_layout_and_the_compile_status", async () => {
  const { previews } = await setup();
  for (const region of ["Viewport and My Blueprint", "Graph", "Details", "Preview and assets", "My Blueprint"])
    expect(screen.getAllByLabelText(region).length).toBeGreaterThan(0);
  expect(screen.getByRole("navigation", { name: "Breadcrumbs" }).textContent).toContain("AnimGraph");
  // Unreal's node names on the cards and in the palette.
  expect(screen.getByTestId("anim-card-move").textContent).toContain("Blend");
  expect(screen.getByTestId("anim-card-idle").textContent).toContain("Sequence Player");
  expect(screen.getByTestId(`anim-card-Output Pose`).textContent).toContain("Output Pose");
  const palette = screen.getByRole("listbox", { name: "Anim nodes" });
  for (const label of ["State Machine", "Sequence Player", "Blend Multi", "Blend Poses by Int"])
    expect(within(palette).getByText(label)).toBeTruthy();
  // spare is played by nothing: compiled with a warning, which the results name.
  expect(screen.getByRole("status", { name: "Compile status" }).textContent).toBe("Compiled with warnings");
  fireEvent.click(screen.getByRole("button", { name: "Compile" }));
  expect(screen.getByRole("dialog", { name: "Compiler Results" }).textContent).toContain("spare");
  // The viewport previews the graph from its start.
  await waitFor(() => expect(previews.length).toBeGreaterThan(0));
  expect(previews[0]).toMatchObject({ path: PATH, reset: true });
  // Variables and graphs in My Blueprint.
  const variables = screen.getByRole("listbox", { name: "Variables" });
  expect(
    within(variables)
      .getAllByRole("option")
      .map((o) => o.textContent),
  ).toEqual(["gaitInt", "speedFloat", "waveTrigger"]);
  expect(within(screen.getByRole("listbox", { name: "Graphs" })).getByText("AnimGraph")).toBeTruthy();
});

test("a_graph_that_does_not_compile_says_why_instead_of_previewing", async () => {
  const { previews } = await setup(hero(), [
    { message: "top's shot plays nothing; connect a node to it", node: "top" },
  ]);
  expect(screen.getByRole("status", { name: "Compile status" }).textContent).toBe("Compile errors");
  expect(screen.getByTestId("anim-card-top").textContent).toContain("plays nothing");
  expect(screen.getByLabelText("Animation Blueprint viewport").textContent).toContain("plays nothing");
  expect(previews).toHaveLength(0);
});

test("palette_details_and_variables_each_make_one_apply", async () => {
  const { applied } = await setup();
  // A palette click adds a node (not the root: the graph has one).
  fireEvent.click(within(screen.getByRole("listbox", { name: "Anim nodes" })).getByText("Blend"));
  await waitFor(() => expect(applied).toHaveLength(1));
  // The unplaced cards are pinned first (adding one moves none), then the new node.
  expect(applied[0]).toEqual([
    ...pinEdits(hero(), wholeGraph(hero())),
    { AddNode: { name: "blend", node: { Blend2: { a: "", b: "", amount: "" } }, at: expect.any(Array) } },
  ]);

  // Details: a Blend's amount picks from the float variables.
  fireEvent.click(screen.getByTestId("anim-card-move"));
  const details = await screen.findByLabelText("Node move");
  const amount = within(details).getByLabelText("Amount") as HTMLSelectElement;
  expect([...amount.options].map((o) => o.value)).toEqual(["", "speed"]);
  fireEvent.change(within(details).getByLabelText("Node Name"), { target: { value: "locomotion" } });
  fireEvent.blur(within(details).getByLabelText("Node Name"));
  await waitFor(() => expect(applied).toHaveLength(2));
  expect(applied[1]).toEqual([{ RenameNode: { name: "move", to: "locomotion" } }]);

  // A variable's default; then a new variable by kind.
  fireEvent.click(within(screen.getByRole("listbox", { name: "Variables" })).getByText("speed"));
  const variable = await screen.findByLabelText("Variable speed");
  fireEvent.change(within(variable).getByLabelText("Default Value"), { target: { value: "0.5" } });
  fireEvent.blur(within(variable).getByLabelText("Default Value"));
  await waitFor(() => expect(applied).toHaveLength(3));
  expect(applied[2]).toEqual([{ SetParameter: { name: "speed", value: { Float: 0.5 } } }]);
  fireEvent.click(screen.getByRole("button", { name: "Add Variable" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Bool" }));
  await waitFor(() => expect(applied).toHaveLength(4));
  expect(applied[3]).toEqual([{ AddParameter: { name: "new_bool", value: { Bool: false } } }]);

  // Tidy is one call for every node.
  fireEvent.click(screen.getByRole("button", { name: "Tidy" }));
  await waitFor(() => expect(applied).toHaveLength(5));
  expect(applied[4]).toHaveLength(6);
});

test("an_engine_refusal_shows_and_find_dims_other_cards", async () => {
  await setup({
    ...hero(),
    nodes: { ...hero().nodes, refuse_me: { Clip: { clip: WALK } } },
  });
  // React Flow keeps cards hidden until it can measure them, which jsdom can't.
  fireEvent.click(await screen.findByLabelText("delete refuse_me"));
  expect((await screen.findByRole("alert")).textContent).toContain("no such node refuse_me");
  fireEvent.change(screen.getByLabelText("Find"), { target: { value: "wal" } });
  await waitFor(() =>
    expect(screen.getByTestId("anim-card-idle").closest(".react-flow__node")?.className).toContain("cn-anim-dim"),
  );
  expect(screen.getByTestId("anim-card-walk").closest(".react-flow__node")?.className).not.toContain("cn-anim-dim");
  await act(async () => {
    fireEvent.keyDown(screen.getByLabelText("Find"), { key: "Enter" });
  });
  expect(await screen.findByLabelText("Node walk")).toBeTruthy();
});
