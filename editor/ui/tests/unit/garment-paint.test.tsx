// The garment paint brush and panel (M8 8.10c): the engine paints (`cloth.paint`) and draws the
// tint and ring (`cloth.brush`); the page forwards the pointer and groups each stroke into one
// transaction, so one stroke is one undo.
import { act, fireEvent, render, screen } from "@testing-library/react";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { GarmentPaint } from "../../src/garment/GarmentPaint";
import { PaintBrush, type BrushSettings } from "../../src/garment/stroke";
import { formatValue, legendGradient, parseLegend, type Legend } from "../../src/garment/brush";
import { FakeEngine, oneEntity, type Handler } from "./support/engine";

const LEGEND: Legend = {
  map: "max_distance",
  low: 0,
  high: 0.25,
  unit: "m",
  low_label: "skinned",
  high_label: "free",
  low_color: [0.16, 0.42, 0.95],
  high_color: [1, 0.5, 0.1],
};

const VIEW = {
  eye: [0, 1, -3],
  target: [0, 1, 0],
  projection: { Perspective: { fov_y: 0.9, near: 0.1, far: 100 } },
} as const;

const pointer = (x: number) => ({ view: structuredClone(VIEW) as never, x, y: 50, width: 200, height: 100 });

function handlers(hit: boolean): Record<string, Handler> {
  return {
    ...oneEntity({ translation: [0, 0, 0] }),
    "entity.get": () => ({
      id: "cape",
      components: { Name: "Cape", WornGarment: { garment: "garments/cape.garment.ron", proxies: null } },
    }),
    "query.run": () => ({
      rows: [{ id: "cape", components: { Name: "Cape", WornGarment: { garment: "garments/cape.garment.ron" } } }],
    }),
    "viewport.pointer_ray": (p) => ({ origin: [Number(p["x"]) / 100, 1, -3], direction: [0, 0, 1] }),
    "cloth.brush": (p) => ({
      hit: hit && p["origin"] !== undefined ? p["origin"] : null,
      normal: hit && p["origin"] !== undefined ? [0, 0, -1] : null,
      legend: p["entity"] === undefined ? null : { ...LEGEND, map: p["map"] },
    }),
    "cloth.paint": () => ({ path: "garments/cape.garment.ron", changed: 3, anchors: 3 }),
    "cloth.set_map": () => ({ path: "garments/cape.garment.ron" }),
    "txn.begin": () => ({ txn: "t1" }),
    "txn.commit": () => ({ ops: 1 }),
    "txn.abort": () => ({ ops: 0 }),
    "txn.undo": () => ({}),
  };
}

const SETTINGS: BrushSettings = {
  entity: "cape",
  map: "max_distance",
  mode: "Paint",
  value: 0,
  radius: 0.15,
  falloff: "Smooth",
  mirror: true,
};

async function brushOn(hit = true) {
  const engine = new FakeEngine(handlers(hit));
  const session = await EditorSession.open(new EngineClient(engine));
  const brush = new PaintBrush(session);
  return { engine, brush };
}

const methods = (engine: FakeEngine) =>
  engine.calls.map((c) => c.method).filter((m) => m.startsWith("cloth.") || m.startsWith("txn."));

test("legends become a gradient and values read with their unit", () => {
  expect(legendGradient(LEGEND)).toBe("linear-gradient(to right, rgb(41 107 242), rgb(255 128 26))");
  expect(formatValue(0.1, "m")).toBe("0.10 m");
  expect(formatValue(0.5, "")).toBe("0.50");
  expect(parseLegend(LEGEND)).toEqual(LEGEND);
  expect(parseLegend({ ...LEGEND, low: "0" })).toBeUndefined();
  expect(parseLegend(null)).toBeUndefined();
});

test("showing a garment asks the engine for its tint, and switching off clears it", async () => {
  const { engine, brush } = await brushOn();
  await brush.show(SETTINGS);
  expect(engine.called("cloth.brush").at(-1)).toEqual({
    entity: "cape",
    map: "max_distance",
    radius: 0.15,
    mirror: true,
  });
  await brush.off();
  expect(engine.called("cloth.brush").at(-1)).toEqual({});
});

test("hovering casts the pointer's ray through the engine and moves the ring", async () => {
  const { engine, brush } = await brushOn();
  await brush.show(SETTINGS);
  brush.move(pointer(40));
  await brush.idle();
  expect(engine.called("viewport.pointer_ray").at(-1)).toMatchObject({ x: 40, y: 50, width: 200, height: 100 });
  expect(engine.called("cloth.brush").at(-1)).toMatchObject({
    entity: "cape",
    origin: [0.4, 1, -3],
    direction: [0, 0, 1],
  });
  expect(engine.called("cloth.paint")).toHaveLength(0);
});

test("a stroke paints each hit inside one transaction and commits once", async () => {
  const { engine, brush } = await brushOn();
  await brush.show(SETTINGS);
  brush.down(pointer(10));
  for (let x = 11; x < 30; x++) brush.move(pointer(x));
  await brush.up();
  const seq = methods(engine);
  const begin = seq.indexOf("txn.begin");
  expect(seq.filter((m) => m === "txn.begin")).toHaveLength(1);
  expect(seq.at(-1)).toBe("txn.commit");
  const paints = engine.called("cloth.paint");
  expect(paints.length).toBeGreaterThan(0);
  expect(paints.length).toBeLessThan(20);
  expect(seq.indexOf("cloth.paint")).toBeGreaterThan(begin);
  expect(paints[0]).toEqual({
    entity: "cape",
    map: "max_distance",
    at: [[0.1, 1, -3]],
    mode: "Paint",
    value: 0,
    radius: 0.15,
    falloff: "Smooth",
    mirror: true,
    actor: "human:local",
  });
  expect(engine.called("txn.begin")[0]).toMatchObject({ actor: "human:local" });
  expect(engine.called("txn.commit")[0]).toEqual({ txn: "t1", actor: "human:local" });
});

test("a stroke that never meets the garment leaves no edit", async () => {
  const { engine, brush } = await brushOn(false);
  await brush.show(SETTINGS);
  brush.down(pointer(10));
  brush.move(pointer(20));
  await brush.up();
  expect(engine.called("cloth.paint")).toHaveLength(0);
  expect(engine.called("txn.commit")).toHaveLength(0);
  expect(engine.called("txn.abort")).toEqual([{ txn: "t1", actor: "human:local" }]);
});

async function panel() {
  const engine = new FakeEngine(handlers(true));
  const session = await EditorSession.open(new EngineClient(engine));
  let tool: PaintBrush | undefined;
  render(<GarmentPaint session={session} selected="cape" onTool={(t) => (tool = t)} />);
  await screen.findByRole("region", { name: "Garment paint" });
  await act(async () => {});
  return { engine, tool: () => tool };
}

test("the panel shows the author's layout", async () => {
  await panel();
  expect((await screen.findByLabelText("Garment")).textContent).toContain("cape.garment.ron");
  expect((screen.getByLabelText("Map") as HTMLSelectElement).value).toBe("max_distance");
  for (const mode of ["Paint", "Erase", "Smooth"]) expect(screen.getByRole("radio", { name: mode })).toBeTruthy();
  expect((screen.getByRole("radio", { name: "Paint" }) as HTMLInputElement).checked).toBe(true);
  expect((screen.getByLabelText("Value") as HTMLInputElement).value).toBe("0.1");
  expect((screen.getByLabelText("Radius") as HTMLInputElement).value).toBe("0.15");
  expect((screen.getByLabelText("Falloff") as HTMLSelectElement).value).toBe("Smooth");
  expect((screen.getByRole("checkbox", { name: "X axis" }) as HTMLInputElement).checked).toBe(true);
  const legend = await screen.findByTestId("paint-legend");
  for (const text of ["0 m", "0.25 m", "(skinned)", "(free)"]) expect(legend.textContent).toContain(text);
  expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Fill all" })).toBeTruthy();
});

test("the panel hands the viewport a brush and shows the map's tint", async () => {
  const { engine, tool } = await panel();
  expect(tool()).toBeInstanceOf(PaintBrush);
  expect(engine.called("cloth.brush").at(-1)).toMatchObject({ entity: "cape", map: "max_distance", radius: 0.15 });
  fireEvent.change(screen.getByLabelText("Map"), { target: { value: "mass" } });
  await act(async () => {});
  expect(engine.called("cloth.brush").at(-1)).toMatchObject({ map: "mass" });
});

test("fill all sets the whole map, and undo undoes as the editor", async () => {
  const { engine } = await panel();
  fireEvent.change(screen.getByLabelText("Value"), { target: { value: "0.2" } });
  fireEvent.click(screen.getByRole("button", { name: "Fill all" }));
  await act(async () => {});
  expect(engine.called("cloth.set_map").at(-1)).toEqual({
    path: "garments/cape.garment.ron",
    map: "max_distance",
    value: { Uniform: 0.2 },
    actor: "human:local",
  });
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await act(async () => {});
  expect(engine.called("txn.undo").at(-1)).toEqual({ actor: "human:local" });
});

test("a selection that wears no garment shows no panel", async () => {
  const engine = new FakeEngine({ ...handlers(true), ...oneEntity({ translation: [0, 0, 0] }) });
  const session = await EditorSession.open(new EngineClient(engine));
  let tool: PaintBrush | undefined = undefined;
  render(<GarmentPaint session={session} selected="e1" onTool={(t) => (tool = t)} />);
  await act(async () => {});
  expect(screen.queryByRole("region", { name: "Garment paint" })).toBeNull();
  expect(tool).toBeUndefined();
});

// M18 18.8: the panel's title is a section strip, like the Inspector's component headers.
test("the_garment_title_is_a_section_strip", async () => {
  await panel();
  const region = screen.getByRole("region", { name: "Garment paint" });
  expect(region.querySelector(".cn-section")?.textContent).toBe("Garment paint");
});
