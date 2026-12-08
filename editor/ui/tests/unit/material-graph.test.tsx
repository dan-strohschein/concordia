// The material's layer graph (M18 18.25, ADR-0385): the graph model's edits keep the engine's
// rules, unfinished drafts never save, and Edit in Graph opens the graph tab.
import { act, fireEvent, render, screen, within } from "@testing-library/react";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import {
  addNode,
  autoLayout,
  connect,
  disconnect,
  OUTPUT,
  problem,
  removeNode,
  renameNode,
  toGraph,
} from "../../src/material/graphModel";
import { MaterialGraph } from "../../src/material/MaterialGraph";
import type { MaterialJson } from "../../src/material/model";
import { INITIAL, openTab } from "../../src/workspace/tabs";
import { FakeEngine, oneEntity } from "./support/engine";

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;

const PATH = "materials/paint.material.ron";

const carPaint = (): MaterialJson => ({
  nodes: {
    paint: { Slab: { base_color: [0.6, 0.1, 0.05, 1], roughness: 0.5 } },
    coat: { Slab: { base_color: [0, 0, 0, 1], roughness: 0.15 } },
    coated: { Vertical: { top: "coat", bottom: "paint" } },
  },
  root: "coated",
  alpha_mode: "Opaque",
  double_sided: false,
  unlit: false,
});

test("cards_and_wires_follow_the_material", () => {
  const { nodes, edges } = toGraph(carPaint(), {});
  expect(nodes.map((n) => n.id).sort()).toEqual(["coat", "coated", OUTPUT, "paint"].sort());
  expect(edges.map((e) => e.id).sort()).toEqual(
    ["coated->output::surface", "coat->coated:top", "paint->coated:bottom"].sort(),
  );
  // Laid out from the output leftwards, the same every time.
  const at = autoLayout(carPaint());
  expect(at[OUTPUT]).toEqual({ x: 0, y: 0 });
  expect(at["coated"]?.x).toBeLessThan(0);
  expect(at["coat"]?.x).toBeLessThan(at["coated"]?.x ?? 0);
  expect(autoLayout(carPaint())).toEqual(at);
});

test("a_new_card_is_unfinished_until_wired_into_the_output", () => {
  const [added, name] = addNode(carPaint(), "Horizontal");
  expect(name).toBe("blend");
  expect(problem(added)).toMatch(/Blend "blend" needs its a input/);
  const a = connect(added, "coated", "blend", "a");
  const b = a && connect(a, "paint", "blend", "b");
  expect(b && problem(b)).toBe('"blend" isn\'t connected to the output.');
  const done = b && connect(b, "blend", OUTPUT, "surface");
  expect(done?.root).toBe("blend");
  expect(done && problem(done)).toBeUndefined();
});

test("a_wire_that_makes_a_loop_is_refused", () => {
  expect(connect(carPaint(), "coated", "coated", "top")).toBeUndefined();
  const [m] = addNode(carPaint(), "Coverage");
  const wired = connect(m, "coated", "coverage", "node");
  expect(wired && connect(wired, "coverage", "coated", "top")).toBeUndefined();
  expect(connect(carPaint(), "coat", "coated", "nope")).toBeUndefined();
});

test("removing_and_unplugging_leave_the_inputs_open", () => {
  const removed = removeNode(carPaint(), "coat");
  expect(removed.nodes["coated"]).toEqual({ Vertical: { top: "", bottom: "paint" } });
  expect(problem(removed)).toMatch(/needs its top input/);
  expect(disconnect(carPaint(), OUTPUT, "surface").root).toBe("");
  expect(problem(disconnect(carPaint(), OUTPUT, "surface"))).toBe("Connect a layer to the output.");
});

test("renaming_follows_every_reference_and_keeps_the_engine_rule", () => {
  const renamed = renameNode(carPaint(), "paint", "base-paint");
  expect(renamed?.nodes["coated"]).toEqual({ Vertical: { top: "coat", bottom: "base-paint" } });
  expect(renameNode(carPaint(), "coated", "top")?.root).toBe("top");
  expect(renameNode(carPaint(), "paint", "coat")).toBeUndefined();
  expect(renameNode(carPaint(), "paint", "has space")).toBeUndefined();
  expect(renameNode(carPaint(), "paint", "output:")).toBeUndefined();
});

test("material_graph_tabs_open_materials_only", () => {
  expect(openTab(INITIAL, { kind: "material-graph", path: PATH }).active).toBe(`material-graph:${PATH}`);
  expect(openTab(INITIAL, { kind: "material-graph", path: "graphs/a.graph.ron" })).toBe(INITIAL);
});

async function setup() {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "material.get": () => ({ material: carPaint(), migrated: false, id: "a1" }),
    "material.preview": () => ({ image: { mime_type: "image/png", data_base64: "AAAA" }, width: 4, height: 4 }),
    "material.edit": () => ({ id: "a1", written: true }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  render(<MaterialGraph session={session} path={PATH} shown />);
  await screen.findByTestId("material-card-coat");
  return { engine };
}

test("an_unfinished_card_shows_why_and_never_saves_and_deleting_it_leaves_the_file_alone", async () => {
  const { engine } = await setup();
  await act(async () => {
    fireEvent.click(screen.getByRole("option", { name: "Layer" }));
  });
  expect(screen.getByRole("alert").textContent).toBe('"layer" isn\'t connected to the output.');
  expect(engine.called("material.edit")).toHaveLength(0);
  // The preview keeps the saved material while the draft can't render.
  const preview = engine.called("material.preview").at(-1)?.["material"] as MaterialJson;
  expect(Object.keys(preview.nodes)).not.toContain("layer");
  await act(async () => {
    fireEvent.click(within(screen.getByTestId("material-card-layer")).getByLabelText("delete layer"));
  });
  // Back to what the file holds: nothing to save.
  expect(engine.called("material.edit")).toHaveLength(0);
  expect(screen.queryByRole("alert")).toBeNull();
});

test("selecting_an_operator_shows_its_own_fields_and_renaming_saves", async () => {
  const { engine } = await setup();
  await act(async () => {
    fireEvent.click(screen.getByTestId("material-card-coated"));
  });
  const name = await screen.findByLabelText("Rename coated");
  fireEvent.change(name, { target: { value: "stack" } });
  await act(async () => {
    fireEvent.blur(name);
  });
  const saved = engine.called("material.edit").at(-1)?.["material"] as MaterialJson;
  expect(saved.root).toBe("stack");
  expect(Object.keys(saved.nodes).sort()).toEqual(["coat", "paint", "stack"]);
});
