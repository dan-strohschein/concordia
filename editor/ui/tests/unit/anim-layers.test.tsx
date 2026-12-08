// Bone layers (M20 20.8): Details shows the selected bone's pose at the playhead and a layer field
// per animated part; typing or dragging previews through `anim.render`'s `layers`, Key and Auto Key
// write layer keys (`anim.key_set` target layers), and the Tracks group lists layer channels with
// Apply Layers, Remove Layers and the curve editor on layers.
import { act, fireEvent, screen, within } from "@testing-library/react";
import { expect, test } from "vitest";

import { layerBone } from "../../src/anim/timeline/Timeline";
import { clipInfo, openAnim, WALK, WAVE } from "./support/anim";

const HEAD_Z = "head.rotation.z";
const LAYERS = {
  [HEAD_Z]: [
    { frame: 0, value: 0 },
    { frame: 24, value: 30 },
  ],
  "head.rotation.x": [{ frame: 12, value: 5 }],
};
const BONES = [{ bone: "head", parts: ["translation", "rotation"] }];

const POSE = { translation: [[0, 1, 0]], rotation: [[0, 0, 12]] };

/** Opens `clip` with `layers` on head, which the clip moves and turns; layer values sample to 4 on z. */
function openLayered(clip = WAVE, layers: Record<string, { frame: number; value: number }[]> = LAYERS) {
  const parts = { bones: BONES, layers };
  return openAnim(clip, parts, {
    "anim.clip_get": (p) =>
      p["samples"] === true
        ? { ...clipInfo(clip.startsWith("asset:"), parts), samples: [{ bone: "head", from: p["from"], ...POSE }] }
        : clipInfo(clip.startsWith("asset:"), parts),
    "anim.key_get": (p) => ({
      rate: 30,
      frames: 48,
      looping: true,
      rig: null,
      channels: Object.keys(layers).map((channel) => ({
        channel,
        keys: [],
        samples: (p["frames"] as number[]).map((frame) => ({ frame, value: channel === HEAD_Z ? 4 : 0 })),
      })),
    }),
  });
}

/** Selects `bone` in the Skeleton Tree. */
async function selectBone(name: string) {
  await act(async () => {
    fireEvent.click(screen.getByRole("tab", { name: "Skeleton Tree" }));
  });
  const tree = await screen.findByRole("tree", { name: "Skeleton Tree" });
  await act(async () => {
    fireEvent.click(within(tree).getByRole("treeitem", { name }));
  });
  await act(async () => undefined);
}

test("layer_bones_are_the_channel_name_less_part_and_axis", () => {
  expect(layerBone("head.rotation.z")).toBe("head");
  expect(layerBone("arm.l.translation.x")).toBe("arm.l");
});

test("details_show_the_pose_at_the_playhead_and_a_layer_field_per_animated_part", async () => {
  const { engine } = await openLayered();
  await selectBone("head");
  const details = screen.getByLabelText("Bone head");
  expect(within(details).getByText("0, 1, 0")).toBeTruthy();
  expect(within(details).getByText("0, 0, 12")).toBeTruthy();
  expect(within(details).getByRole("group", { name: "Translation layer" })).toBeTruthy();
  expect(within(details).getByRole("group", { name: "Rotation layer" })).toBeTruthy();
  expect(within(details).queryByRole("group", { name: "Scale layer" })).toBeNull();
  const z = within(details).getByRole("textbox", { name: "Rotation Z" }) as HTMLInputElement;
  expect(z.value).toBe("4");
  expect((within(details).getByRole("textbox", { name: "Translation Y" }) as HTMLInputElement).value).toBe("0");
  const asked = engine.called("anim.clip_get").at(-1);
  expect(asked).toMatchObject({ clip: WAVE, samples: true, bones: ["head"], from: 0, to: 0 });
  expect(engine.called("anim.key_get").at(-1)).toMatchObject({ path: WAVE, target: "layers", frames: [0] });
});

test("a_typed_layer_value_previews_then_key_writes_layer_keys", async () => {
  const { engine } = await openLayered();
  await selectBone("head");
  const z = screen.getByRole("textbox", { name: "Rotation Z" });
  await act(async () => {
    fireEvent.change(z, { target: { value: "30" } });
    fireEvent.keyDown(z, { key: "Enter" });
  });
  await act(async () => undefined);
  expect(engine.called("anim.render").at(-1)?.["layers"]).toEqual({ [HEAD_Z]: 30 });
  expect(engine.called("anim.key_set")).toHaveLength(0);
  expect(screen.getByText("Layer (not keyed)")).toBeTruthy();
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /^Key$/ }));
  });
  expect(engine.called("anim.key_set").at(-1)).toEqual({
    path: WAVE,
    target: "layers",
    keys: [{ channel: HEAD_Z, frame: 0, value: 30 }],
    actor: "human:local",
  });
  await act(async () => undefined);
  expect(engine.called("anim.render").at(-1)?.["layers"]).toBeUndefined();
});

test("dragging_a_field_previews_live_and_auto_key_keys_once_on_release", async () => {
  const { engine } = await openLayered();
  await selectBone("head");
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Auto Key/ }));
  });
  const handle = screen.getByRole("slider", { name: "Drag Rotation X" });
  await act(async () => {
    fireEvent.pointerDown(handle, { clientX: 100, pointerId: 1 });
  });
  for (let i = 1; i <= 20; i++) {
    await act(async () => {
      fireEvent.pointerMove(handle, { clientX: 100 + i, pointerId: 1 });
    });
  }
  expect(engine.called("anim.key_set")).toHaveLength(0);
  expect(engine.called("anim.render").at(-1)?.["layers"]).toEqual({ "head.rotation.x": 10 });
  await act(async () => {
    fireEvent.pointerUp(handle, { clientX: 120, pointerId: 1 });
  });
  expect(engine.called("anim.key_set")).toHaveLength(1);
  expect(engine.called("anim.key_set")[0]).toMatchObject({
    target: "layers",
    keys: [{ channel: "head.rotation.x", frame: 0, value: 10 }],
  });
});

test("the_tracks_group_lists_layers_picks_bones_and_applies_or_removes_them", async () => {
  const { engine } = await openLayered();
  const lanes = screen.getByRole("grid", { name: "Track keys" });
  expect(lanes).toBeTruthy();
  const row = screen.getByTitle(HEAD_Z);
  await act(async () => {
    fireEvent.click(row);
  });
  expect(screen.getByLabelText("Bone head")).toBeTruthy();
  const menu = async (name: string) => {
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Tracks menu" }));
    });
    await act(async () => {
      fireEvent.click(screen.getByRole("menuitem", { name }));
    });
  };
  await menu("Apply Layers");
  expect(engine.called("anim.clip_apply").at(-1)?.["edits"]).toEqual([{ ApplyLayers: {} }]);
  await menu("Remove Layers");
  expect(engine.called("anim.clip_apply").at(-1)?.["edits"]).toEqual([{ RemoveLayers: {} }]);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: `Track ${HEAD_Z} menu` }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitem", { name: "Apply Layers to head" }));
  });
  expect(engine.called("anim.clip_apply").at(-1)?.["edits"]).toEqual([{ ApplyLayers: { bones: ["head"] } }]);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: `Track ${HEAD_Z} menu` }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitem", { name: "Remove Track" }));
  });
  expect(engine.called("anim.clip_apply").at(-1)?.["edits"]).toEqual([
    { DeleteKeys: { on: "layers", channel: HEAD_Z, frames: [0, 24] } },
  ]);
});

test("the_curve_editor_and_the_dope_sheet_edit_layer_keys", async () => {
  const { engine } = await openLayered();
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: `Track ${HEAD_Z} menu` }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitem", { name: "Edit Curve" }));
  });
  expect(screen.getByRole("button", { name: "Dope Sheet" })).toBeTruthy();
  expect(screen.queryByRole("grid", { name: "Curve keys" })).toBeNull();
  const timeline = screen.getByLabelText("Timeline editor");
  await act(async () => {
    fireEvent.keyDown(timeline, { key: "Enter" });
  });
  await act(async () => undefined);
  expect(engine.called("anim.clip_apply").at(-1)?.["edits"]).toEqual([
    { SetKeys: { on: "layers", channel: HEAD_Z, keys: [{ frame: 0, value: 7 }] } },
  ]);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Dope Sheet" }));
  });
  const key = within(screen.getByRole("grid", { name: "Track keys" })).getAllByRole("gridcell")[0] as HTMLElement;
  await act(async () => {
    fireEvent.pointerDown(key, { clientX: 0, clientY: 0, pointerId: 1 });
  });
  await act(async () => {
    fireEvent.pointerUp(key, { clientX: 0, clientY: 0, pointerId: 1 });
  });
  await act(async () => {
    fireEvent.keyDown(timeline, { key: "Delete" });
  });
  expect(engine.called("anim.clip_apply").at(-1)?.["edits"]).toEqual([
    { DeleteKeys: { on: "layers", channel: "head.rotation.x", frames: [12] } },
  ]);
});

test("imported_clips_show_the_pose_but_cannot_layer", async () => {
  const { engine } = await openLayered(WALK, {});
  await selectBone("head");
  expect(screen.getByText("Create an editable copy to layer this bone.")).toBeTruthy();
  expect(screen.queryByRole("textbox", { name: "Rotation Z" })).toBeNull();
  expect(engine.called("anim.key_get")).toHaveLength(0);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Tracks menu" }));
  });
  expect(screen.getByRole("menuitem", { name: "Apply Layers" }).getAttribute("aria-disabled")).toBe("true");
});

test("a_bone_the_clip_does_not_move_shows_its_rest_pose", async () => {
  await openLayered();
  await selectBone("hand_r");
  const details = screen.getByLabelText("Bone hand_r");
  expect(within(details).getByText("arm_r")).toBeTruthy();
  expect(within(details).queryByRole("group", { name: "Rotation layer" })).toBeNull();
});
