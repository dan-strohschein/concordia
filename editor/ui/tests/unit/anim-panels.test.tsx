// The Sequence editor's panels (M20 20.5): the Skeleton Tree (joint order, search, filters,
// selection shared with the viewport's picks, windowed), Asset Details and Details, Preview Scene
// Settings, the Preview Mesh menu and the Asset Browser (click previews, double-click opens).
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { AnimEditor } from "../../src/anim/AnimEditor";
import { imagePoint, pickJoint, type SkeletonBone, skeletonRows } from "../../src/anim/skeleton";
import { SkeletonTree } from "../../src/anim/SkeletonTree";
import { EditorSession } from "../../src/engine/session";
import { FakeEngine, oneEntity } from "./support/engine";

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;

const bone = (name: string, parent?: number): SkeletonBone => ({
  name,
  parent: parent ?? null,
  translation: [0, 1, 0],
  rotation: [0, 0, 90],
  scale: [1, 1, 1],
});
/** pelvis → spine → (neck → head, arm_r → hand_r), pelvis → leg_l. */
const BONES = [
  bone("pelvis"),
  bone("spine", 0),
  bone("neck", 1),
  bone("head", 2),
  bone("arm_r", 1),
  bone("hand_r", 4),
  bone("leg_l", 0),
];

test("the_tree_keeps_joint_order_and_search_keeps_ancestors", () => {
  const names = (rows: ReturnType<typeof skeletonRows>) => rows.map((r) => `${r.depth}:${r.node.id}`);
  expect(names(skeletonRows(BONES, "all", "", new Set()))).toEqual([
    "0:pelvis",
    "1:spine",
    "2:neck",
    "3:head",
    "2:arm_r",
    "3:hand_r",
    "1:leg_l",
  ]);
  expect(names(skeletonRows(BONES, "all", "HAND", new Set()))).toEqual(["0:pelvis", "1:spine", "2:arm_r", "3:hand_r"]);
  expect(names(skeletonRows(BONES, "animated", "", new Set(["head"])))).toEqual([
    "0:pelvis",
    "1:spine",
    "2:neck",
    "3:head",
  ]);
  expect(skeletonRows(BONES, "none", "", new Set())).toEqual([]);
  expect(skeletonRows(BONES, "all", "zzz", new Set())).toEqual([]);
});

test("picks_land_on_the_nearest_joint_inside_the_drawn_image", () => {
  const joints = [
    { name: "head", x: 100, y: 20 },
    { name: "neck", x: 100, y: 30 },
  ];
  expect(pickJoint(joints, 101, 22)).toBe("head");
  expect(pickJoint(joints, 100, 27)).toBe("neck");
  expect(pickJoint(joints, 300, 300)).toBeUndefined();
  // A 200×100 image drawn in a 400×400 box: scaled 2×, centred vertically (100 px bands).
  const box = { left: 0, top: 0, width: 400, height: 400 };
  expect(imagePoint(box, 200, 100, 200, 200)).toEqual({ x: 100, y: 50 });
  expect(imagePoint(box, 200, 100, 200, 50)).toBeUndefined();
  expect(imagePoint({ ...box, width: 0 }, 200, 100, 1, 1)).toBeUndefined();
});

/** The fastest of five renders of a chain of `count` bones (the tree's own cost, not noise). */
function fastestRender(count: number): number {
  const bones = Array.from({ length: count }, (_, i) => bone(`b${i}`, i === 0 ? undefined : i - 1));
  let took = Infinity;
  for (let i = 0; i < 5; i++) {
    document.body.innerHTML = "";
    const start = performance.now();
    render(<SkeletonTree bones={bones} animated={new Set()} selected="b3" onSelect={() => undefined} />);
    took = Math.min(took, performance.now() - start);
  }
  return took;
}

// The 16 ms frame budget is measured alone (6.8 ms, plans/M20 20.5); under the parallel suite jsdom
// timing swings, so this asserts what keeps it there: only the window renders, so 200 bones cost
// what 20 do.
test("a_200_bone_tree_renders_only_its_window_and_costs_what_20_bones_do", () => {
  fastestRender(20); // warm up
  const small = fastestRender(20);
  const large = fastestRender(200);
  expect(screen.getAllByRole("treeitem").length).toBeLessThanOrEqual(40);
  expect(large).toBeLessThan(small * 2 + 4);
});

const WALK = "asset:m1#clip/walk";
const WAVE = "assets/anim/clips/wave.clip.ron";
const PNG = { mime_type: "image/png", data_base64: "AAAA" };

const info = (imported: boolean) => ({
  kind: imported ? "imported" : "text",
  read_only: imported,
  rate: 30,
  frames: 48,
  looping: imported ? null : true,
  tracks: ["1"],
  events: [],
  curves: {},
  layers: {},
  bones: [{ bone: "head", parts: [{ part: "rotation", keys: [0] }] }],
  samples: [],
});

const CLIPS = [
  { name: "walk", clip: WALK, kind: "imported", file: "assets/m.glb", frames: 48, rate: 30, matched: 7, unmatched: [] },
  {
    name: "idle",
    clip: "asset:m1#clip/idle",
    kind: "imported",
    file: "assets/m.glb",
    frames: 60,
    rate: 30,
    matched: 7,
    unmatched: [],
  },
  {
    name: "crane",
    clip: "asset:c1#clip/peck",
    kind: "imported",
    file: "assets/c.glb",
    frames: 20,
    rate: 30,
    matched: 0,
    unmatched: ["beak"],
  },
  { name: "wave", clip: WAVE, kind: "text", file: WAVE, frames: 48, rate: 30, matched: 7, unmatched: [] },
];

let frames: FrameRequestCallback[] = [];
let now = 0;
beforeEach(() => {
  frames = [];
  now = 0;
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
  vi.stubGlobal("cancelAnimationFrame", () => undefined);
  localStorage.clear();
});
afterEach(() => vi.unstubAllGlobals());

async function runFrames(count: number) {
  for (let i = 0; i < count; i++) {
    now += 1000 / 60;
    const due = frames;
    frames = [];
    await act(async () => due.forEach((cb) => cb(now)));
  }
}

async function setup(clip: string) {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "anim.clip_get": (p) => info(String(p["clip"]).startsWith("asset:")),
    "anim.clips": () => ({ clips: CLIPS }),
    "anim.skeleton": () => ({ skin: "asset:m1#skin/0", bones: BONES }),
    "anim.clip_apply": () => ({ path: WAVE, written: true }),
    "project.files": () => ({
      files: [
        { path: "assets/m.glb", kind: "model", size: 1, asset: "m1", importer: "gltf" },
        { path: "assets/c.glb", kind: "model", size: 1, asset: "c1", importer: "gltf" },
      ],
    }),
    "anim.render": (p) => ({
      image: PNG,
      width: 200,
      height: 100,
      frame: p["frame"],
      frames: 48,
      rate: 30,
      stats: {},
      joints: [
        { name: "head", x: 100, y: 20 },
        { name: "hand_r", x: 150, y: 60 },
      ],
      mesh: (p["mesh"] as string | undefined) ?? "asset:m1",
    }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const opened: string[] = [];
  render(<AnimEditor session={session} clip={clip} shown onOpenClip={(c) => opened.push(c)} />);
  await screen.findByRole("toolbar", { name: "Animation toolbar" });
  await act(async () => undefined);
  return { engine, opened };
}

const tab = async (name: string) =>
  act(async () => {
    fireEvent.click(screen.getByRole("tab", { name }));
  });

test("the_skeleton_tree_and_viewport_share_the_selection", async () => {
  const { engine } = await setup(WAVE);
  await tab("Skeleton Tree");
  const tree = await screen.findByRole("tree", { name: "Skeleton Tree" });
  expect(
    within(tree)
      .getAllByRole("treeitem")
      .map((r) => r.getAttribute("aria-label")),
  ).toContain("hand_r");
  await act(async () => {
    fireEvent.click(within(tree).getByRole("treeitem", { name: "hand_r" }));
  });
  expect(engine.called("anim.render").at(-1)?.["overlays"]).toEqual({ bones: true, selected: "hand_r" });
  expect(screen.getByLabelText("Bone hand_r").textContent).toContain("arm_r");
  // A click in the viewport (not a drag) picks the joint drawn there.
  const stage = screen.getByRole("img", { name: "Animation viewport" });
  stage.getBoundingClientRect = () => ({ left: 0, top: 0, width: 400, height: 400 }) as DOMRect;
  await act(async () => {
    fireEvent.pointerDown(stage, { clientX: 200, clientY: 140 });
    fireEvent.pointerUp(stage, { clientX: 201, clientY: 141 });
  });
  expect(within(tree).getByRole("treeitem", { name: "head" }).getAttribute("aria-selected")).toBe("true");
  await act(async () => {
    fireEvent.pointerDown(stage, { clientX: 5, clientY: 5 });
    fireEvent.pointerUp(stage, { clientX: 5, clientY: 5 });
  });
  expect(within(tree).queryAllByRole("treeitem", { selected: true })).toHaveLength(0);
});

test("the_gear_menu_filters_bones_and_search_narrows_them", async () => {
  await setup(WAVE);
  await tab("Skeleton Tree");
  const tree = await screen.findByRole("tree", { name: "Skeleton Tree" });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Bone filters" }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: /Show Animated Bones/ }));
  });
  expect(
    within(tree)
      .getAllByRole("treeitem")
      .map((r) => r.getAttribute("aria-label")),
  ).toEqual(["pelvis", "spine", "neck", "head"]);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Bone filters" }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: /Show All Bones/ }));
  });
  await act(async () => {
    fireEvent.change(screen.getByRole("searchbox", { name: "Search Skeleton Tree" }), { target: { value: "leg" } });
  });
  expect(
    within(tree)
      .getAllByRole("treeitem")
      .map((r) => r.getAttribute("aria-label")),
  ).toEqual(["pelvis", "leg_l"]);
});

test("the_asset_browser_previews_on_click_and_opens_on_double_click", async () => {
  const { engine, opened } = await setup(WAVE);
  const list = await screen.findByRole("listbox", { name: "Animations" });
  await screen.findByRole("option", { name: /idle/ });
  expect(within(list).queryByRole("option", { name: /crane/ })).toBeNull(); // its bones don't fit
  await act(async () => {
    fireEvent.click(screen.getByRole("checkbox", { name: "All" }));
  });
  expect(within(list).getByRole("option", { name: /crane/ })).toBeTruthy();
  await act(async () => {
    fireEvent.click(within(list).getByRole("option", { name: /idle/ }));
  });
  expect(screen.getByRole("status").textContent).toContain("Previewing idle");
  expect(engine.called("anim.render").at(-1)?.["clip"]).toBe("asset:m1#clip/idle");
  await act(async () => {
    fireEvent.click(within(list).getByRole("option", { name: /idle/ }));
  });
  expect(screen.queryByRole("status")).toBeNull();
  expect(engine.called("anim.render").at(-1)?.["clip"]).toBe(WAVE);
  await act(async () => {
    fireEvent.doubleClick(within(list).getByRole("option", { name: /walk/ }));
  });
  expect(opened).toEqual([WALK]);
  expect(engine.called("anim.clips").some((p) => p["mesh"] === "asset:m1")).toBe(true);
});

test("preview_mesh_saves_on_a_text_clip_and_previews_on_an_imported_one", async () => {
  const { engine } = await setup(WAVE);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Preview Mesh/ }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: /c\.glb/ }));
  });
  expect(engine.called("anim.clip_apply").at(-1)).toMatchObject({
    clip: WAVE,
    edits: [{ SetHeader: { preview_mesh: "asset:c1" } }],
    actor: "human:local",
  });
  document.body.innerHTML = "";
  const imported = await setup(WALK);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Preview Mesh/ }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: /c\.glb/ }));
  });
  expect(imported.engine.called("anim.clip_apply")).toHaveLength(0);
  expect(imported.engine.called("anim.render").at(-1)?.["mesh"]).toBe("asset:c1");
});

test("asset_details_edit_the_header_of_a_text_clip_only", async () => {
  const { engine } = await setup(WAVE);
  await act(async () => {
    fireEvent.click(screen.getByRole("checkbox", { name: "Loop" }));
  });
  expect(engine.called("anim.clip_apply").at(-1)).toMatchObject({ edits: [{ SetHeader: { looping: false } }] });
  document.body.innerHTML = "";
  await setup(WALK);
  expect(screen.queryByRole("checkbox", { name: "Loop" })).toBeNull();
  expect(screen.getByRole("tabpanel", { name: "Asset Details" }).textContent).toContain("Imported (read-only)");
});

test("preview_scene_settings_change_the_render_and_the_playback_speed", async () => {
  const { engine } = await setup(WAVE);
  await tab("Preview Scene Settings");
  await act(async () => {
    fireEvent.click(screen.getByRole("radio", { name: "Night" }));
    fireEvent.click(screen.getByRole("checkbox", { name: /Floor/ }));
    fireEvent.click(screen.getByRole("checkbox", { name: /Show Bones/ }));
  });
  expect(engine.called("anim.render").at(-1)).toMatchObject({
    lighting: "night",
    floor: false,
    overlays: { bones: false },
  });
  await act(async () => {
    fireEvent.change(screen.getByRole("combobox", { name: "Playback Speed" }), { target: { value: "2" } });
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Play Forward" }));
  });
  await runFrames(31); // half a second at 2×: 30 frames
  expect(Number(screen.getByLabelText("Frame").textContent?.split(" ")[0])).toBeCloseTo(30, 0);
});
