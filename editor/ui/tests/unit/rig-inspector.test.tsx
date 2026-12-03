// The rig in the Inspector (M12 12.13b): a RigInstance's controls grouped by declared space and
// edited with component.patch, and a .rig.ron picked in the FileSystem dock edited with rig.apply.
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { FileSystem } from "../../src/files/FileSystem";
import { Inspector } from "../../src/inspector/Inspector";
import { FakeEngine, RpcFailure, oneEntity, schema } from "./support/engine";

type Json = Record<string, unknown>;

const RIG = "asset:01a238a6-4bd0-7681-a3cf-f66d8d0f1805";
const PATH = "assets/anim/rigs/strider.rig.ron";
const IDENTITY = { translation: [0, 0, 0], rotation: [0, 0, 0, 1], scale: [1, 1, 1] };

async function commit(input: HTMLElement, value: string) {
  fireEvent.change(input, { target: { value } });
  await act(async () => {
    fireEvent.blur(input);
  });
}

/** A strider entity `e1` whose RigInstance sets only `foot_fl`. */
function rigged(): FakeEngine {
  return new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "entity.get": () => ({
      id: "e1",
      components: {
        RigInstance: {
          rig: RIG,
          mode: "Presentation",
          controls: { foot_fl: { Vec3: [0.9, 0, 0.7] } },
          params: {},
          weight: 1,
        },
      },
    }),
    "rig.validate": (p) => {
      expect(p).toEqual({ rig: RIG });
      return {
        ok: true,
        diagnostics: [],
        warnings: [],
        units: [],
        note: null,
        controls: [
          { name: "body", value: "Transform", space: "Root" },
          { name: "foot_fl", value: "Vec3", space: "World" },
          { name: "foot_fr", value: "Vec3", space: "World" },
          { name: "gain", value: "F32", space: "Root" },
          { name: "knee_fl", value: "Vec3", space: { Control: "foot_fl" } },
        ],
      };
    },
    "rig.evaluate": () => ({
      controls: {
        body: { Transform: IDENTITY },
        foot_fl: { Vec3: [0.9, 0, 0.7] },
        foot_fr: { Vec3: [-1.9, 0.3, 1] },
        gain: { F32: 0.5 },
        knee_fl: { Vec3: [0, 0.8, 0.2] },
      },
    }),
    "component.patch": () => ({ previous: null }),
  });
}

test("rig_instance_inspector_edits_send_component_patch", async () => {
  const engine = rigged();
  const session = await EditorSession.open(new EngineClient(engine));
  render(<Inspector session={session} entity="e1" />);
  const world = await screen.findByRole("group", { name: "World controls" });
  // Controls are grouped by the space each declares, in the rig's order.
  const groups = screen.getAllByRole("group").map((g) => g.getAttribute("aria-label"));
  expect(groups.filter((g) => g?.endsWith(" controls"))).toEqual([
    "Root controls",
    "World controls",
    "Control foot_fl controls",
  ]);
  const control = (name: string) => screen.getByRole("group", { name });
  expect(within(world).getByRole("group", { name: "foot_fr" })).toBeTruthy();
  const root = screen.getByRole("group", { name: "Root controls" });
  expect(within(root).getByRole("group", { name: "gain" })).toBeTruthy();
  // An unset control shows the value the rig gives it now.
  expect((within(control("foot_fr")).getByLabelText("Vec3 x") as HTMLInputElement).value).toBe("-1.9");
  expect(within(control("foot_fr")).getByText("(rig value)")).toBeTruthy();
  expect(within(control("foot_fl")).queryByText("(rig value)")).toBeNull();

  await commit(within(control("foot_fr")).getByLabelText("Vec3 y"), "0.45");
  expect(engine.called("component.patch")).toEqual([
    {
      entity: "e1",
      component: "RigInstance",
      patch: { controls: { foot_fr: { Vec3: [-1.9, 0.45, 1] } } },
      actor: "human:local",
    },
  ]);
  await commit(within(control("gain")).getByLabelText("F32"), "0.25");
  expect(engine.called("component.patch").at(-1)).toMatchObject({ patch: { controls: { gain: { F32: 0.25 } } } });
  // The component's own fields still edit the whole component.
  expect(engine.called("component.set")).toHaveLength(0);
  expect(screen.getByLabelText("Weight")).toBeTruthy();
});

test("a RigInstance whose rig can't be evaluated still lists its controls; a bad reply is reported", async () => {
  const engine = rigged();
  engine.handlers["rig.evaluate"] = () => {
    throw new RpcFailure(-32602, "no skeleton yet");
  };
  const session = await EditorSession.open(new EngineClient(engine));
  render(<Inspector session={session} entity="e1" />);
  const foot = await screen.findByRole("group", { name: "foot_fl" });
  expect((within(foot).getByLabelText("Vec3 x") as HTMLInputElement).value).toBe("0.9");
  expect(screen.getByRole("group", { name: "foot_fr" })).toBeTruthy();

  engine.handlers["rig.validate"] = () => ({ controls: [{ name: "x", value: "Vec3", space: 3 }] });
  // An agent changes the component: its controls are read again.
  const changed = engine.handlers["entity.get"]?.({}) as { components: { RigInstance: Json } };
  changed.components.RigInstance["weight"] = 0.5;
  engine.handlers["entity.get"] = () => changed;
  await act(async () => {
    engine.event({ topic: "edit", entities: ["e1"] });
  });
  expect((await screen.findByRole("alert")).textContent).toContain("unexpected engine reply");
});

/** rig.apply's reflected params, as the engine generates them. */
const applySchema = (): unknown =>
  JSON.parse(readFileSync(join(__dirname, "../fixtures/schemas/methods/rig.apply.params.schema.json"), "utf8"));

const strider = (): Json => ({
  version: 1,
  skeleton: `${RIG}#skin/0`,
  params: { reach: { F32: 1 } },
  controls: {
    foot_fl: {
      value: "Vec3",
      space: "World",
      initial: { Vec3: [0.9, 0, 0.7] },
      limits: null,
      shape: null,
      animatable: true,
    },
  },
  units: {
    leg_fl: {
      SetBone: { bone: "leg_fl_foot", space: "World", value: { Control: "foot_fl" }, weight: { Lit: { F32: 1 } } },
    },
  },
  setup: [],
  forward: ["leg_fl"],
  backward: [],
  symmetry: null,
});

async function rigFile(apply: (p: Json) => unknown) {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "schema.get": (p) =>
      p["name"] === "rig.apply"
        ? { schema: { method: "rig.apply", params: applySchema() } }
        : { schema: schema(String(p["name"])) },
    "rig.read": (p) => {
      expect(p).toEqual({ path: PATH });
      return { rig: strider(), diagnostics: [{ kind: "MissingBone", path: "/units/leg_fl", message: "no bone" }] };
    },
    "rig.apply": apply,
  });
  const session = await EditorSession.open(new EngineClient(engine));
  render(<Inspector session={session} entity={undefined} file={PATH} />);
  await screen.findByRole("group", { name: "foot_fl" });
  return engine;
}

test("rig_file_inspector_edits_send_rig_apply", async () => {
  const engine = await rigFile(() => ({ ok: true, applied: true, written: true, diagnostics: [], note: null }));
  expect(screen.getByText(PATH)).toBeTruthy();
  expect(within(screen.getByRole("list", { name: "Problems" })).getByText(/no bone/)).toBeTruthy();

  const control = screen.getByRole("group", { name: "foot_fl" });
  await act(async () => {
    fireEvent.click(within(control).getByRole("checkbox", { name: "Animatable" }));
  });
  const [edit] = engine.called("rig.apply");
  expect(edit).toMatchObject({ path: PATH, actor: "human:local" });
  expect(edit?.["edits"]).toEqual([
    {
      ReplaceControl: {
        name: "foot_fl",
        control: { ...((strider()["controls"] as Json)["foot_fl"] as Json), animatable: false },
      },
    },
  ]);

  await commit(within(screen.getByRole("group", { name: "reach" })).getByLabelText("F32"), "2");
  expect(engine.called("rig.apply").at(-1)?.["edits"]).toEqual([{ SetParam: { name: "reach", value: { F32: 2 } } }]);

  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Remove leg_fl" }));
  });
  expect(engine.called("rig.apply").at(-1)?.["edits"]).toEqual([{ RemoveUnit: { name: "leg_fl" } }]);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(engine.called("rig.read").length).toBeGreaterThan(1);
});

test("a refused rig edit shows the engine's reasons", async () => {
  await rigFile(() => ({
    ok: false,
    applied: false,
    written: false,
    diagnostics: [{ kind: "UnknownName", path: "/controls/foot_fl", message: "edit 0 (RemoveControl): no control" }],
    note: null,
  }));
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Remove foot_fl" }));
  });
  expect((await screen.findByRole("alert")).textContent).toContain("edit 0 (RemoveControl): no control");
});

test("clicking a rig in the FileSystem dock selects it for the Inspector", async () => {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "project.files": () => ({
      files: [
        { path: PATH, kind: "other", size: 10, asset: "a1", importer: "rig" },
        { path: "assets/notes.txt", kind: "other", size: 10, asset: null, importer: null },
      ],
    }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const onSelectFile = vi.fn();
  render(<FileSystem session={session} onOpenScene={vi.fn()} onSelectFile={onSelectFile} />);
  fireEvent.click(await screen.findByText("strider.rig.ron"));
  expect(onSelectFile).toHaveBeenCalledWith(PATH);
  fireEvent.click(screen.getByText("notes.txt"));
  expect(onSelectFile).toHaveBeenCalledTimes(1);
});
