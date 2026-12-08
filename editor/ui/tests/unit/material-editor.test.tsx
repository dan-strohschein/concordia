// The material tab (M18 18.24, ADR-0385): a draft previews while a control moves, letting go saves
// once with material.edit, refusals stay on screen, and the tab rules accept only materials.
import { act, fireEvent, render, screen } from "@testing-library/react";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import type { Field } from "../../src/inspector/widgets";
import { ImageChooserProvider, useChooseImage } from "../../src/material/ImageChooser";
import { MaterialEditor } from "../../src/material/MaterialEditor";
import {
  DEFAULT_VIEW,
  groupFields,
  layerNames,
  orbit,
  previewParams,
  withLayer,
  zoom,
  type MaterialJson,
} from "../../src/material/model";
import { INITIAL, openTab, tabId } from "../../src/workspace/tabs";
import { FakeEngine, RpcFailure, oneEntity } from "./support/engine";

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;

const PATH = "materials/paint.material.ron";

const carPaint = (): MaterialJson => ({
  nodes: {
    paint: { Slab: { base_color: [0.6, 0.1, 0.05, 1], roughness: 0.5, metallic: 0, specular: 0.5, haze: null } },
    coat: { Slab: { base_color: [0, 0, 0, 1], roughness: 0.15, metallic: 0, specular: 0.5, haze: null } },
    coated: { Vertical: { top: "coat", bottom: "paint" } },
  },
  root: "coated",
  alpha_mode: "Opaque",
  double_sided: false,
  unlit: false,
});

const PNG = { mime_type: "image/png", data_base64: "AAAA" };

const FILES = [
  { path: "textures/rust.png", kind: "image", size: 1, asset: null, importer: "image" },
  { path: "textures/moss.png", kind: "image", size: 1, asset: "b7", importer: "image" },
  { path: "scenes/a.scene.ron", kind: "scene", size: 1, asset: null, importer: null },
];

async function setup(refuse = false) {
  let saved = carPaint();
  const engine = new FakeEngine({
    "project.files": () => ({ files: FILES }),
    "asset.import": () => ({ id: "c9" }),
    ...oneEntity({ translation: [0, 0, 0] }),
    "material.get": () => ({ material: saved, migrated: false, id: "a1" }),
    "material.preview": () => ({ image: PNG, width: 4, height: 4 }),
    "material.edit": (p) => {
      if (refuse) throw new RpcFailure(-32602, "material: roughness out of range", { kind: "InvalidParams" });
      saved = p["material"] as MaterialJson;
      return { id: "a1", written: true };
    },
  });
  const session = await EditorSession.open(new EngineClient(engine));
  render(<MaterialEditor session={session} path={PATH} shown />);
  await screen.findByRole("slider", { name: "Roughness" });
  return { engine };
}

const roughnessOf = (m: unknown, layer: string) =>
  ((m as MaterialJson).nodes[layer] as { Slab: { roughness: number } }).Slab.roughness;

test("moving_a_slider_previews_the_draft_and_letting_go_saves_it_once", async () => {
  const { engine } = await setup();
  const slider = screen.getByRole("slider", { name: "Roughness" });
  // The first layer reached from the root is the coat.
  expect((slider as HTMLInputElement).value).toBe("0.15");
  await act(async () => {
    fireEvent.change(slider, { target: { value: "0.4" } });
    fireEvent.change(slider, { target: { value: "0.6" } });
  });
  const previews = engine.called("material.preview");
  expect(roughnessOf(previews.at(-1)?.["material"], "coat")).toBe(0.6);
  expect(previews.at(-1)?.["frames"]).toBe(1);
  expect(engine.called("material.edit")).toHaveLength(0);
  await act(async () => {
    fireEvent.pointerUp(slider);
  });
  const edits = engine.called("material.edit");
  expect(edits).toHaveLength(1);
  expect(edits[0]?.["path"]).toBe(PATH);
  expect(edits[0]?.["actor"]).toBe("human:local");
  expect(roughnessOf(edits[0]?.["material"], "coat")).toBe(0.6);
  expect(roughnessOf(edits[0]?.["material"], "paint")).toBe(0.5);
});

test("a_refused_change_stays_on_screen_with_the_reason_and_can_be_reverted", async () => {
  await setup(true);
  const slider = screen.getByRole("slider", { name: "Roughness" });
  await act(async () => {
    fireEvent.change(slider, { target: { value: "0.9" } });
    fireEvent.pointerUp(slider);
  });
  expect((await screen.findByRole("alert")).textContent).toContain("roughness out of range");
  expect((slider as HTMLInputElement).value).toBe("0.9");
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Revert" }));
  });
  expect((screen.getByRole("slider", { name: "Roughness" }) as HTMLInputElement).value).toBe("0.15");
});

test("the_layer_picker_switches_layers_and_the_bar_switches_the_preview", async () => {
  const { engine } = await setup();
  expect(screen.getByText(/2 layers combined by 1 operator/)).toBeTruthy();
  await act(async () => {
    fireEvent.change(screen.getByRole("combobox", { name: "Layer" }), { target: { value: "paint" } });
  });
  expect((screen.getByRole("slider", { name: "Roughness" }) as HTMLInputElement).value).toBe("0.5");
  await act(async () => {
    fireEvent.click(screen.getByRole("radio", { name: "Night" }));
  });
  expect(engine.called("material.preview").at(-1)?.["lighting"]).toBe("night");
});

test("tabs_open_materials_only", () => {
  const opened = openTab(INITIAL, { kind: "material", path: PATH });
  expect(opened.active).toBe(`material:${PATH}`);
  expect(tabId({ kind: "material", path: PATH })).toBe(`material:${PATH}`);
  expect(openTab(INITIAL, { kind: "material", path: "scenes/a.scene.ron" })).toBe(INITIAL);
});

test("layers_are_listed_from_the_root_then_by_name", () => {
  const m = carPaint();
  m.nodes["spare"] = { Slab: {} };
  expect(layerNames(m)).toEqual(["coat", "paint", "spare"]);
  const changed = withLayer(m, "paint", { roughness: 0.9 });
  expect(changed.nodes["paint"]).toEqual({ Slab: { roughness: 0.9 } });
  expect(m.nodes["paint"]).not.toEqual(changed.nodes["paint"]);
});

test("every_layer_field_lands_in_a_group_and_unknown_ones_in_other", () => {
  const field = (name: string): Field => ({ name, label: name, doc: "", widget: { kind: "json" }, optional: false });
  const groups = groupFields([field("roughness"), field("haze"), field("future_lobe")]);
  expect(groups.map((g) => [g.title, g.fields.map((f) => f.name)])).toEqual([
    ["Base", ["roughness"]],
    ["Extra lobes", ["haze"]],
    ["Other", ["future_lobe"]],
  ]);
});

test("orbit_and_zoom_stay_in_range_and_quick_frames_ask_for_one_frame", () => {
  const up = orbit(DEFAULT_VIEW, 0, 1000);
  expect(up.pitch).toBe(85);
  expect(Math.abs(orbit(DEFAULT_VIEW, 2000, 0).yaw)).toBeLessThanOrEqual(180);
  expect(zoom(DEFAULT_VIEW, 100000).distance).toBe(8);
  expect(zoom(DEFAULT_VIEW, -100000).distance).toBe(1.2);
  const quick = previewParams(carPaint(), DEFAULT_VIEW, 5000, 0.2, true);
  expect([quick["width"], quick["height"], quick["frames"]]).toEqual([1024, 1, 1]);
  expect("frames" in previewParams(carPaint(), DEFAULT_VIEW, 100, 100, false)).toBe(false);
});

test("the_file_button_lists_the_projects_images_and_imports_the_one_chosen", async () => {
  const { engine } = await setup();
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Choose Base Color Texture" }));
  });
  const list = await screen.findByRole("listbox", { name: "Project images" });
  expect([...list.querySelectorAll("li")].map((li) => li.textContent)).toEqual([
    "textures/rust.png",
    "textures/moss.png",
  ]);
  await act(async () => {
    fireEvent.click(screen.getByRole("option", { name: "textures/rust.png" }));
  });
  expect(engine.called("asset.import")).toEqual([{ path: "textures/rust.png", actor: "human:local" }]);
  const saved = engine.called("material.edit").at(-1)?.["material"] as MaterialJson;
  expect((saved.nodes["coat"] as { Slab: Record<string, unknown> }).Slab["base_color_texture"]).toBe("asset:c9");
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("the_system_picker_answers_when_there_is_one_and_its_refusal_shows", async () => {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "project.files": () => ({ files: FILES }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const answers: (string | undefined)[] = [];
  let picked: () => Promise<string | undefined> = () => Promise.resolve("textures/moss.png");
  function Probe() {
    const choose = useChooseImage();
    const ask = () =>
      void choose?.().then(
        (r) => answers.push(r),
        (e: unknown) => answers.push(String((e as Error).message)),
      );
    return <button onClick={ask}>pick</button>;
  }
  render(
    <ImageChooserProvider session={session} picker={() => picked()}>
      <Probe />
    </ImageChooserProvider>,
  );
  const pick = async () =>
    act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "pick" }));
    });
  await pick();
  picked = () => Promise.reject(new Error("x.png is outside the project"));
  await pick();
  picked = () => Promise.resolve(undefined);
  await pick();
  // An imported image keeps its id: nothing is imported for it.
  expect(answers).toEqual(["asset:b7", "x.png is outside the project", undefined]);
  expect(engine.called("asset.import")).toHaveLength(0);
  expect(screen.queryByRole("dialog")).toBeNull();
});
