// The fracture panel (M8 8.10c): fracture a mesh into a recipe and make it breakable in one undo
// step, preview its pieces pushed apart, and pick the engine-drawn destruction layers.
import { act, fireEvent, render, screen } from "@testing-library/react";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { FracturePanel } from "../../src/fracture/FracturePanel";
import { patternFor, recipePath } from "../../src/fracture/fracture";
import { FakeEngine, oneEntity, type Handler } from "./support/engine";

function handlers(components: Record<string, unknown>): Record<string, Handler> {
  return {
    ...oneEntity({ translation: [0, 0, 0] }),
    "entity.get": () => ({ id: "e1", components }),
    "fracture.generate": (p) => ({ path: p["path"], pieces: [], cache_key: "k" }),
    "destruction.preview": () => ({ breakables: 1, pieces: 8 }),
    "txn.begin": () => ({ txn: "t1" }),
    "txn.commit": () => ({ ops: 2 }),
  };
}

const CUBE = { Name: "Pyramid 0.0", MeshRenderer: { mesh: "builtin:mesh/cube", material: "builtin:material/default" } };

async function setup(components: Record<string, unknown> = CUBE) {
  const engine = new FakeEngine(handlers(components));
  const session = await EditorSession.open(new EngineClient(engine));
  const layers: string[][] = [];
  render(<FracturePanel session={session} selected="e1" onLayers={(l) => layers.push(l)} />);
  await screen.findByRole("region", { name: "Fracture" });
  return { engine, layers };
}

test("recipes are named after the entity, and patterns carry their count", () => {
  expect(recipePath("Pyramid 0.0", "e1")).toBe("breakables/pyramid-0-0.breakable.ron");
  expect(recipePath(undefined, "0193-ab")).toBe("breakables/0193-ab.breakable.ron");
  expect(patternFor("Uniform", 8)).toEqual({ Uniform: { cells: 8 } });
  expect(patternFor("Slices", 3)).toEqual({ Slices: { normal: [1, 0, 0], count: 3 } });
});

test("fracturing cuts a recipe and makes the entity breakable in one transaction", async () => {
  const { engine } = await setup();
  fireEvent.change(screen.getByLabelText("Cells"), { target: { value: "6" } });
  fireEvent.click(screen.getByRole("button", { name: "Fracture" }));
  await act(async () => {});
  const seq = engine.calls.map((c) => c.method).filter((m) => m !== "entity.get");
  const at = (m: string) => seq.indexOf(m);
  expect(at("txn.begin")).toBeLessThan(at("fracture.generate"));
  expect(at("fracture.generate")).toBeLessThan(at("component.set"));
  expect(at("component.set")).toBeLessThan(at("txn.commit"));
  expect(engine.called("fracture.generate")[0]).toEqual({
    mesh: "builtin:mesh/cube",
    pattern: { Uniform: { cells: 6 } },
    seed: 1,
    path: "breakables/pyramid-0-0.breakable.ron",
    actor: "human:local",
  });
  expect(engine.called("component.set")[0]).toEqual({
    entity: "e1",
    component: "Breakable",
    value: { recipe: "breakables/pyramid-0-0.breakable.ron", anchors: [], impact_radius: 1 },
    actor: "human:local",
  });
  expect(engine.called("destruction.preview").at(-1)).toEqual({ explode: 0 });
});

test("the explode slider previews the pieces pushed apart", async () => {
  const { engine, layers } = await setup({ ...CUBE, Breakable: { recipe: "breakables/c.breakable.ron" } });
  fireEvent.change(screen.getByLabelText("Explode"), { target: { value: "0.8" } });
  await act(async () => {});
  expect(engine.called("destruction.preview").at(-1)).toEqual({ explode: 0.8 });
  expect(layers.at(-1)).toEqual(["fracture_pieces"]);
});

test("the overlay toggles pick engine-drawn layers", async () => {
  const { layers } = await setup({ ...CUBE, Breakable: { recipe: "breakables/c.breakable.ron" } });
  fireEvent.click(screen.getByRole("checkbox", { name: "Bonds" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Strain" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Fields" }));
  await act(async () => {});
  expect(layers.at(-1)).toEqual(["fracture_bonds", "destruction_strain", "fields"]);
  fireEvent.click(screen.getByRole("checkbox", { name: "Pieces" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Clusters" }));
  await act(async () => {});
  expect(layers.at(-1)).toEqual([
    "fracture_pieces",
    "fracture_bonds",
    "fracture_clusters",
    "destruction_strain",
    "fields",
  ]);
});

test("an entity without a mesh shows no panel", async () => {
  const engine = new FakeEngine(handlers({ Name: "Empty" }));
  const session = await EditorSession.open(new EngineClient(engine));
  render(<FracturePanel session={session} selected="e1" onLayers={() => undefined} />);
  await act(async () => {});
  expect(screen.queryByRole("region", { name: "Fracture" })).toBeNull();
});

// M18 18.8: the panel's title is a section strip, like the Inspector's component headers.
test("the_fracture_title_is_a_section_strip", async () => {
  await setup();
  const region = screen.getByRole("region", { name: "Fracture" });
  expect(region.querySelector(".cn-section")?.textContent).toBe("Fracture");
});
