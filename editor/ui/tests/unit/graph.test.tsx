// The graph panel (M4 4.11a, K4–K9): a pure Engine API client over `graph.read`,
// `graph.list_nodes` and `graph.apply`.
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { GraphPanel } from "../../src/graph/GraphPanel";
import { gradientId } from "../../src/graph/GraphWire";
import {
  connectEdit,
  familyOf,
  kindOfType,
  resolveTypes,
  toFlow,
  withVariables,
  type GraphJson,
  type Library,
  type NodeDef,
} from "../../src/graph/model";
import { FakeEngine, oneEntity } from "./support/engine";

// React Flow measures with these; jsdom has neither.
class FakeResizeObserver {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;
(globalThis as unknown as { DOMMatrixReadOnly: unknown }).DOMMatrixReadOnly = class {
  m22 = 1;
};

const id = (n: number) => `0193b0f2-0000-7000-8000-${n.toString(16).padStart(12, "0")}`;
const PATH = "graphs/rise.graph.ron";

/** "On tick, if dt > 0.01, move up by dt": four nodes, three data links, two exec links. */
const graph: GraphJson = {
  id: id(100),
  kind: "Event",
  version: 1,
  signature: { inputs: [], outputs: [], pure: false },
  variables: [],
  nodes: {
    [id(1)]: { op: "event.on_tick", inputs: {} },
    [id(2)]: { op: "math.gt", inputs: { a: { Link: [id(1), "dt"] }, b: { Value: { Float: 0.01 } } } },
    [id(3)]: { op: "branch", inputs: { cond: { Link: [id(2), "out"] } } },
    [id(4)]: { op: "set.Health.value", inputs: { value: { Link: [id(1), "dt"] } } },
  },
  exec: [
    [id(1), "out", id(3), "in"],
    [id(3), "true", id(4), "in"],
  ],
  layout: { [id(1)]: [0, 0] },
};

const pin = (name: string, ty: string, required = true) => ({ name, ty, required });
const library = {
  "event.on_tick": {
    op: "event.on_tick",
    category: "Events",
    docs: "Every tick.",
    pure: false,
    event: true,
    dynamic: false,
    exec_in: [],
    exec_out: ["out"],
    inputs: [],
    outputs: [pin("entity", "EntityId", false), pin("dt", "f32", false)],
  },
  "math.gt": {
    op: "math.gt",
    category: "Math",
    docs: "a > b.",
    pure: true,
    event: false,
    dynamic: false,
    exec_in: [],
    exec_out: [],
    inputs: [pin("a", "Scalar"), pin("b", "Scalar")],
    outputs: [pin("out", "bool", false)],
  },
  branch: {
    op: "branch",
    category: "Flow",
    docs: "If.",
    pure: false,
    event: false,
    dynamic: false,
    exec_in: ["in"],
    exec_out: ["true", "false"],
    inputs: [pin("cond", "bool")],
    outputs: [],
  },
  "set.Health.value": {
    op: "set.Health.value",
    category: "Components",
    docs: "Sets it.",
    pure: false,
    event: false,
    dynamic: false,
    exec_in: ["in"],
    exec_out: ["out"],
    inputs: [pin("entity", "EntityId", false), pin("value", "f32")],
    outputs: [],
  },
};

function engineWith(read: () => unknown) {
  return new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "graph.list_nodes": () => ({ nodes: library }),
    "graph.read": read,
    "graph.apply": () => ({ ok: true, diagnostics: [], added: [], reloaded: false, reload_error: null }),
  });
}

const reading = (diagnostics: unknown[] = [], authors: Record<string, string> = {}) => ({
  text: "Graph(...)",
  graph,
  diagnostics,
  authors,
});

test("graph_panel_renders_nodes_and_edges_from_fixture", async () => {
  const flow = toFlow(graph, library, [], {});
  expect(flow.nodes.map((n) => n.data.op).sort()).toEqual(["branch", "event.on_tick", "math.gt", "set.Health.value"]);
  const data = flow.edges.filter((e) => !e.data?.exec);
  const exec = flow.edges.filter((e) => e.data?.exec);
  expect(data).toHaveLength(3);
  expect(exec).toHaveLength(2);
  expect(data.find((e) => e.target === id(2))).toMatchObject({
    source: id(1),
    sourceHandle: "out:dt",
    targetHandle: "in:a",
  });
  expect(exec.find((e) => e.target === id(4))).toMatchObject({
    source: id(3),
    sourceHandle: "exec-out:true",
    targetHandle: "exec-in:in",
  });
  // Nodes without a saved position are laid out, and none overlap.
  const positions = flow.nodes.map((n) => `${Math.round(n.position.x)},${Math.round(n.position.y)}`);
  expect(new Set(positions).size).toBe(4);
  expect(flow.nodes.find((n) => n.id === id(1))?.position).toEqual({ x: 0, y: 0 });

  const session = await EditorSession.open(new EngineClient(engineWith(() => reading())));
  render(<GraphPanel session={session} path={PATH} />);
  for (const op of ["event.on_tick", "math.gt", "branch", "set.Health.value"]) {
    // Node titles (the palette lists every op too).
    expect(await screen.findByText(op, { selector: ".cn-graph-node-name" })).toBeTruthy();
  }
  // Constants only where a constant fits: not on entity pins.
  expect(screen.getByLabelText(`${id(2)} b`)).toBeTruthy();
  expect(screen.queryByLabelText(`${id(4)} entity`)).toBeNull();
  // Long ops widen their node.
  const wide = flow.nodes.find((n) => n.id === id(4))?.width ?? 0;
  expect(wide).toBeGreaterThan(flow.nodes.find((n) => n.id === id(3))?.width ?? 0);
});

test("graph_panel_edit_sends_graph_apply_with_human_actor", async () => {
  // Connecting two pins is one Connect (data) or ConnectExec (control flow) edit.
  expect(connectEdit({ source: id(1), sourceHandle: "out:dt", target: id(4), targetHandle: "in:value" })).toEqual({
    Connect: { from: id(1), from_pin: "dt", to: id(4), to_pin: "value" },
  });
  expect(
    connectEdit({ source: id(3), sourceHandle: "exec-out:false", target: id(4), targetHandle: "exec-in:in" }),
  ).toEqual({
    ConnectExec: { from: id(3), from_pin: "false", to: id(4), to_pin: "in" },
  });
  expect(
    connectEdit({ source: id(3), sourceHandle: "exec-out:false", target: id(4), targetHandle: "in:value" }),
  ).toBeUndefined();

  const engine = engineWith(() => reading());
  const session = await EditorSession.open(new EngineClient(engine));
  render(<GraphPanel session={session} path={PATH} />);
  // Editing a constant: one graph.apply, as the editor's actor.
  const b = await screen.findByLabelText(`${id(2)} b`);
  fireEvent.change(b, { target: { value: "0.5" } });
  fireEvent.blur(b);
  await waitFor(() => expect(engine.called("graph.apply")).toHaveLength(1));
  expect(engine.called("graph.apply")[0]).toEqual({
    path: PATH,
    actor: "human:local",
    edits: [{ SetValue: { node: id(2), pin: "b", value: { Float: 0.5 } } }],
  });
  // Deleting a node.
  fireEvent.click(screen.getByRole("button", { name: `delete ${id(3)}` }));
  await waitFor(() => expect(engine.called("graph.apply")).toHaveLength(2));
  expect(engine.called("graph.apply")[1]?.["edits"]).toEqual([{ RemoveNode: { id: id(3) } }]);
  // Adding one from the palette.
  fireEvent.change(screen.getByRole("searchbox", { name: "add node" }), { target: { value: "math.g" } });
  fireEvent.click(await screen.findByRole("option", { name: /math\.gt/ }));
  await waitFor(() => expect(engine.called("graph.apply")).toHaveLength(3));
  const added = engine.called("graph.apply")[2]?.["edits"] as { AddNode: { op: string; id: string | null } }[];
  expect(added[0]?.AddNode.op).toBe("math.gt");
});

test("graph_panel_shows_diagnostics_on_offending_pin", async () => {
  const diagnostic = {
    code: "type_mismatch",
    node_id: id(3),
    pin: "cond",
    message: "`branch`'s `cond` expects bool but gets f32",
    suggestion: null,
  };
  const overall = {
    code: "kind_rule",
    node_id: null,
    pin: null,
    message: "an event graph needs an event node",
    suggestion: null,
  };
  const session = await EditorSession.open(new EngineClient(engineWith(() => reading([diagnostic, overall]))));
  render(<GraphPanel session={session} path={PATH} />);
  const node = await screen.findByTestId(`graph-node-${id(3)}`);
  expect(node.getAttribute("aria-invalid")).toBe("true");
  const marker = await screen.findByTestId(`pin-error-${id(3)}-cond`);
  expect(marker.getAttribute("title")).toContain("expects bool but gets f32");
  expect(screen.getByTestId(`graph-node-${id(2)}`).getAttribute("aria-invalid")).toBe("false");
  expect(screen.getByRole("alert").textContent).toContain("an event graph needs an event node");
});

test("graph_panel_rereads_on_edit_events_and_shows_who_changed_each_node", async () => {
  let authors: Record<string, string> = {};
  const engine = engineWith(() => reading([], authors));
  const session = await EditorSession.open(new EngineClient(engine));
  render(<GraphPanel session={session} path={PATH} />);
  await screen.findByText("branch", { selector: ".cn-graph-node-name" });
  expect(engine.called("graph.read")).toHaveLength(1);
  authors = { [id(3)]: "agent:gameplay-programmer" };
  await act(async () => {
    engine.event({ topic: "edit", method: "graph.apply", actor: "agent:gameplay-programmer" });
    await new Promise((r) => setTimeout(r, 20));
  });
  expect(engine.called("graph.read")).toHaveLength(2);
  expect(await screen.findByTestId(`author-${id(3)}`)).toBeTruthy();
  expect(screen.getByTestId(`author-${id(3)}`).textContent).toContain("gameplay-programmer");
  // The canonical text is one click away.
  fireEvent.click(screen.getByRole("button", { name: "view as text" }));
  expect(screen.getByLabelText("graph text").textContent).toBe("Graph(...)");
});

test("graph_panel_constants_follow_the_graph_when_it_changes_underneath", async () => {
  let b = 0.01;
  const engine = engineWith(() => {
    const changed = structuredClone(graph);
    const node = changed.nodes[id(2)];
    if (node) node.inputs["b"] = { Value: { Float: b } };
    return { text: "Graph(...)", graph: changed, diagnostics: [], authors: {} };
  });
  const session = await EditorSession.open(new EngineClient(engine));
  render(<GraphPanel session={session} path={PATH} />);
  const field = (await screen.findByLabelText(`${id(2)} b`)) as HTMLInputElement;
  expect(field.value).toBe("0.01");
  // An undo (or an agent's SetValue) changes the constant; the field shows the new one.
  b = 0.75;
  await act(async () => {
    engine.event({ topic: "edit", method: "txn.undo" });
    await new Promise((r) => setTimeout(r, 20));
  });
  expect((screen.getByLabelText(`${id(2)} b`) as HTMLInputElement).value).toBe("0.75");
});

test("graph_panel_constant_shows_the_graphs_value_when_an_undo_beats_the_reread", async () => {
  // The panel never reads the graph while it holds 0.5: every read says 0.01.
  const engine = engineWith(() => ({ text: "Graph(...)", graph, diagnostics: [], authors: {} }));
  engine.handlers["graph.apply"] = () => ({});
  const session = await EditorSession.open(new EngineClient(engine));
  render(<GraphPanel session={session} path={PATH} />);
  const field = (await screen.findByLabelText(`${id(2)} b`)) as HTMLInputElement;
  fireEvent.change(field, { target: { value: "0.5" } });
  expect(field.value).toBe("0.5");
  fireEvent.keyDown(field, { key: "Enter" });
  fireEvent.blur(field);
  expect(engine.called("graph.apply")).toHaveLength(1);
  expect(field.value).toBe("0.01");
});

// M18 18.3 (ADR-0381): the graph's workspace tab shows agent presence when an agent's edit changed
// this graph; an edit event doesn't name its file, so the panel compares what it reads.
test("graph_panel_reports_an_agent_edit_that_changed_it", async () => {
  let b = 0.01;
  const engine = engineWith(() => {
    const changed = structuredClone(graph);
    const node = changed.nodes[id(2)];
    if (node) node.inputs["b"] = { Value: { Float: b } };
    return { text: "Graph(...)", graph: changed, diagnostics: [], authors: {} };
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const onAgentEdit = vi.fn();
  render(<GraphPanel session={session} path={PATH} onAgentEdit={onAgentEdit} />);
  await screen.findByLabelText(`${id(2)} b`);
  const edit = async (actor: string) =>
    act(async () => {
      engine.event({ topic: "edit", method: "graph.apply", actor });
      await new Promise((r) => setTimeout(r, 20));
    });
  // An agent edit of another graph: this one reads the same, so no presence.
  await edit("agent:gameplay-programmer");
  expect(onAgentEdit).not.toHaveBeenCalled();
  // A human edit that changes it: no presence either.
  b = 0.5;
  await edit("human:local");
  expect(onAgentEdit).not.toHaveBeenCalled();
  // An agent edit that changes it.
  b = 0.75;
  await edit("agent:gameplay-programmer");
  expect(onAgentEdit).toHaveBeenCalledOnce();
});

// M18 18.9: nodes say their state (invalid, ran) for the theme to colour, and sit on a themed canvas.
test("graph_nodes_mark_their_state_and_the_canvas_is_themed", async () => {
  const diagnostic = { code: "type_mismatch", node_id: id(3), pin: "cond", message: "bad", suggestion: null };
  const session = await EditorSession.open(new EngineClient(engineWith(() => reading([diagnostic]))));
  const { container } = render(<GraphPanel session={session} path={PATH} />);
  const node = await screen.findByTestId(`graph-node-${id(3)}`);
  expect(node.classList.contains("cn-graph-node")).toBe(true);
  expect(node.getAttribute("data-state")).toBe("invalid");
  expect(screen.getByTestId(`graph-node-${id(2)}`).getAttribute("data-state")).toBe("idle");
  expect(container.querySelector(".cn-graph")).not.toBeNull();
  const remove = screen.getByRole("button", { name: `delete ${id(3)}` });
  expect(remove.querySelector("[data-icon='close']")).not.toBeNull();
});

test("nodes_take_their_family_colour_from_the_library_category_or_the_op", () => {
  const def = (category: string, event = false) => ({ category, event }) as NodeDef;
  expect(familyOf("math.add", def("Math"))).toBe("math");
  expect(familyOf("quat.from_euler", def("Rotation"))).toBe("vector");
  expect(familyOf("get.Transform", def("Components"))).toBe("component");
  expect(familyOf("on.hit", def("Something new", true))).toBe("event");
  expect(familyOf("var.speed", undefined)).toBe("variable");
  expect(familyOf("branch", undefined)).toBe("flow");
  expect(familyOf("mystery", undefined)).toBe("other");
  const flow = toFlow(graph, library, [], {});
  expect(flow.edges.every((e) => e.type === "wire")).toBe(true);
  expect(flow.nodes.find((n) => n.data.op === "event.on_tick")?.data.family).toBe("event");
});

test("each_wire_has_its_own_valid_gradient_id", () => {
  expect(gradientId("exec:a:out->b:in")).toBe("cn-wire-exec_a_out-_b_in");
  expect(gradientId("x")).not.toBe(gradientId("y"));
});

test("a_graphs_own_variables_get_their_pins_like_the_engine_gives_them", () => {
  const withVars: GraphJson = {
    ...graph,
    nodes: { ...graph.nodes, v1: { op: "var.get.Speed", inputs: {} }, v2: { op: "var.set.Speed", inputs: {} } },
    variables: [{ name: "Speed", ty: "f32", default: null }],
  };
  const flow = toFlow(withVars, library, [], {});
  const get = flow.nodes.find((n) => n.id === "v1")?.data;
  const set = flow.nodes.find((n) => n.id === "v2")?.data;
  expect(get?.def?.outputs).toEqual([{ name: "value", ty: "f32", required: false }]);
  expect(set?.def?.exec_in).toEqual(["in"]);
  expect(set?.def?.inputs.map((p) => p.ty)).toEqual(["f32"]);
  expect(get?.family).toBe("variable");
  // A graph without variables leaves the library alone.
  expect(withVariables(library, graph)).toBe(library);
});

test("the_palette_lists_nodes_by_family_and_filters_by_search", async () => {
  const session = await EditorSession.open(new EngineClient(engineWith(() => reading())));
  render(<GraphPanel session={session} path={PATH} />);
  const list = await screen.findByRole("listbox", { name: "nodes" });
  await waitFor(() => expect(list.querySelectorAll('[role="option"]').length).toBe(Object.keys(library).length));
  const ops = [...list.querySelectorAll('[role="option"]')].map((o) => o.textContent);
  expect(ops[0]).toBe("event.on_tick");
  expect(list.querySelector('[role="option"]')?.getAttribute("draggable")).toBe("true");
  fireEvent.change(screen.getByRole("searchbox", { name: "add node" }), { target: { value: "math" } });
  expect([...list.querySelectorAll('[role="option"]')].every((o) => o.textContent?.includes("math"))).toBe(true);
  expect(screen.getByText(/graph\.check · 0 errors/)).toBeTruthy();
});

test("pin_types_map_to_colour_families", () => {
  expect(kindOfType("bool")).toBe("bool");
  expect(kindOfType("i32")).toBe("int");
  expect(kindOfType("i64")).toBe("int");
  expect(kindOfType("f32")).toBe("float");
  expect(kindOfType("String")).toBe("string");
  expect(kindOfType("Vec3")).toBe("vector");
  expect(kindOfType("Quat")).toBe("rotation");
  expect(kindOfType("EntityId")).toBe("entity");
  expect(kindOfType("AssetRef")).toBe("asset");
  expect(kindOfType("Transform")).toBe("struct");
  expect(kindOfType("List<EntityId>")).toBe("entity");
  expect(kindOfType("Option<f32>")).toBe("float");
  expect(kindOfType("Numeric")).toBe("generic");
});

test("generic_pins_take_the_type_of_what_feeds_them_and_wires_carry_both_ends", () => {
  const lib: Library = {
    "c.speed": {
      inputs: [],
      outputs: [{ name: "v", ty: "f32" }],
      exec_in: [],
      exec_out: [],
      pure: true,
      category: "Test",
    },
    "math.add": {
      inputs: [
        { name: "a", ty: "Numeric", required: true },
        { name: "b", ty: "Numeric", required: true },
      ],
      outputs: [{ name: "out", ty: "Numeric" }],
      exec_in: [],
      exec_out: [],
      pure: true,
      category: "Math",
    },
    "c.set": {
      inputs: [{ name: "v", ty: "i32", required: true }],
      outputs: [],
      exec_in: [],
      exec_out: [],
      pure: true,
      category: "Test",
    },
  } as unknown as Library;
  const g = {
    id: "g",
    kind: "Function",
    layout: {},
    nodes: {
      s: { op: "c.speed", inputs: {} },
      a: { op: "math.add", inputs: { a: { Link: ["s", "v"] }, b: { Value: { Int: 1 } } } },
      t: { op: "c.set", inputs: { v: { Link: ["a", "out"] } } },
    },
    exec: [],
  } as unknown as GraphJson;
  const types = resolveTypes(g, lib);
  expect(types.a?.inputs.a).toBe("f32");
  // A generic pin holding a constant takes the constant's type.
  expect(types.a?.inputs.b).toBe("i32");
  expect(types.a?.outputs.out).toBe("f32");
  const { edges } = toFlow(g, lib, [], {});
  const wire = edges.find((e) => e.target === "t");
  expect([wire?.data?.from, wire?.data?.to]).toEqual(["float", "int"]);
});
