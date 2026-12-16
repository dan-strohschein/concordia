// The Curves group (M20 20.7): the pure key model (ids, box selection, the edits that move, delete,
// reshape and set keys, the value axis and tangent handles) and, in the editor, the dope sheet, Add
// Curve…, the curve editor (drawn from `anim.curve_sample`), Key and Auto Key.
import { act, fireEvent, screen, within } from "@testing-library/react";
import { expect, test, vi } from "vitest";

import {
  byChannel,
  clampMove,
  deleteKeyEdits,
  fitValues,
  handleOffsets,
  keyId,
  type KeyRow,
  keysInBox,
  moveKeyEdits,
  movedSelection,
  parseKeyId,
  sampleFrames,
  setKeyEdits,
  shapeEdits,
  slopeOf,
  valueToY,
  yToValue,
} from "../../src/anim/timeline/keys";
import { KeyLanes } from "../../src/anim/timeline/KeyLanes";
import { fitScale, frameToPx } from "../../src/anim/timeline/model";
import { render } from "@testing-library/react";
import { openAnim, RIG, WALK, WAVE } from "./support/anim";

const ARM = "arm.rotation.z";
const HEAD = "head.value";
const CURVES = {
  [ARM]: [
    { frame: 0, value: 0 },
    { frame: 24, value: 90 },
    { frame: 48, value: 0 },
  ],
  [HEAD]: [{ frame: 12, value: 1 }],
};
const scale = fitScale(48, 600); // 12 px a frame, frame 0 at x = 12

test("key_ids_keep_channels_with_at_signs", () => {
  expect(parseKeyId(keyId("a@b.value", 7))).toEqual({ channel: "a@b.value", frame: 7 });
  expect(byChannel(["x@3", "y@1", "x@1"])).toEqual(
    new Map([
      ["x", [1, 3]],
      ["y", [1]],
    ]),
  );
});

test("moves_are_held_inside_the_clip_and_grouped_per_channel", () => {
  const sel = ["a@2", "a@10", "b@40"];
  expect(clampMove(sel, -5, 48)).toBe(-2);
  expect(clampMove(sel, 20, 48)).toBe(8);
  expect(clampMove(sel, 2.6, 48)).toBe(3);
  expect(clampMove([], 5, 48)).toBe(0);
  expect(moveKeyEdits("curves", sel, 0)).toEqual([]);
  expect(moveKeyEdits("curves", sel, 3)).toEqual([
    { MoveKeys: { on: "curves", channel: "a", frames: [2, 10], by: 3 } },
    { MoveKeys: { on: "curves", channel: "b", frames: [40], by: 3 } },
  ]);
  expect([...movedSelection(sel, 3)]).toEqual(["a@5", "a@13", "b@43"]);
  expect(deleteKeyEdits("layers", ["a@2"])).toEqual([{ DeleteKeys: { on: "layers", channel: "a", frames: [2] } }]);
  expect(shapeEdits("curves", ["a@2"], { interp: "Linear", tangent: { User: [1, 1] } })).toEqual([
    { SetKeyShape: { on: "curves", channel: "a", frames: [2], interp: "Linear", tangent: { User: [1, 1] } } },
  ]);
  expect(setKeyEdits("curves", "a", [{ frame: 4, value: 2 }])).toEqual([
    { SetKeys: { on: "curves", channel: "a", keys: [{ frame: 4, value: 2 }] } },
  ]);
});

test("the_value_axis_and_tangent_handles_round_trip", () => {
  const axis = fitValues([0, 90], 180);
  expect(axis.min).toBeCloseTo(-9);
  expect(axis.max).toBeCloseTo(99);
  for (const v of [-9, 0, 45, 99]) expect(yToValue(axis, valueToY(axis, v))).toBeCloseTo(v, 9);
  expect(fitValues([3, 3], 100)).toMatchObject({ min: 1.8, max: 4.2 });
  expect(fitValues([], 100)).toMatchObject({ min: -1.2, max: 1.2 });
  for (const slope of [-20, -1, 0, 0.5, 30]) {
    const o = handleOffsets(slope, scale, axis);
    expect(Math.hypot(o.dx, o.dy)).toBeCloseTo(36);
    expect(slopeOf(o.dx, o.dy, scale, axis)).toBeCloseTo(slope, 6);
    expect(slopeOf(-o.dx, -o.dy, scale, axis)).toBeCloseTo(slope, 6);
  }
  const along = sampleFrames(scale, 600, 48);
  expect(along[0]).toBe(0);
  expect(along.at(-1)).toBe(48);
  for (let i = 1; i < along.length; i++)
    expect((along[i] as number) - (along[i - 1] as number)).toBeLessThanOrEqual(1 / 6 + 1e-9);
});

/** 10 channels × 100 keys. */
const MANY: KeyRow[] = Array.from({ length: 10 }, (_, r) => ({
  channel: `c${r}.value`,
  keys: Array.from({ length: 100 }, (_, f) => ({ frame: f, value: r })),
}));

test("box_selecting_1000_keys_is_one_pass", () => {
  const wide = fitScale(99, 1200);
  let fastest = Infinity;
  let picked = new Set<string>();
  for (let i = 0; i < 5; i++) {
    const start = performance.now();
    picked = keysInBox(MANY, wide, 22, { x0: 0, x1: 1200, y0: 0, y1: 220 });
    fastest = Math.min(fastest, performance.now() - start);
  }
  expect(picked.size).toBe(1000);
  expect(fastest).toBeLessThan(5);
  expect(keysInBox(MANY, wide, 22, { x0: frameToPx(wide, 9.5), x1: frameToPx(wide, 20.5), y0: 23, y1: 60 }).size).toBe(
    22,
  );

  // In the dope sheet, one gesture over all of them selects them with one update.
  const onSelection = vi.fn();
  render(
    <KeyLanes
      label="k"
      rows={MANY}
      scale={wide}
      width={1200}
      frames={99}
      selection={new Set()}
      onSelection={onSelection}
    />,
  );
  const grid = screen.getByRole("grid", { name: "k" });
  fireEvent.pointerDown(grid, { button: 0, clientX: 0, clientY: 0 });
  for (let i = 1; i <= 20; i++) fireEvent.pointerMove(grid, { clientX: i * 60, clientY: i * 11 });
  fireEvent.pointerUp(grid, { clientX: 1200, clientY: 220 });
  expect(onSelection).toHaveBeenCalledTimes(1);
  expect((onSelection.mock.calls[0]?.[0] as Set<string>).size).toBe(1000);
});

const applied = (engine: { called: (m: string) => Record<string, unknown>[] }) => engine.called("anim.clip_apply");
const text = (parts = {}) => openAnim(WAVE, { curves: CURVES, rig: RIG, ...parts });

async function click(el: HTMLElement, init: Record<string, unknown> = {}) {
  await act(async () => {
    fireEvent.pointerDown(el, { button: 0, ...init });
  });
  await act(async () => {
    fireEvent.pointerUp(el, init);
  });
}

test("the_dope_sheet_selects_moves_and_deletes_keys", async () => {
  const { engine } = await text();
  const keys = screen.getByRole("grid", { name: "Curve keys" });
  const arm24 = within(keys).getByRole("gridcell", { name: `${ARM} key at 24` });
  await click(arm24, { clientX: 300, clientY: 5 });
  expect(arm24.getAttribute("aria-selected")).toBe("true");
  const head12 = within(keys).getByRole("gridcell", { name: `${HEAD} key at 12` });
  await act(async () => {
    fireEvent.pointerDown(head12, { button: 0, shiftKey: true });
  });
  expect(head12.getAttribute("aria-selected")).toBe("true");
  // Drag the pair 3 frames (36 px): one apply on release.
  await act(async () => {
    fireEvent.pointerDown(arm24, { button: 0, clientX: 300, clientY: 5 });
  });
  await act(async () => {
    for (let i = 1; i <= 12; i++) fireEvent.pointerMove(keys, { clientX: 300 + i * 3, clientY: 5 });
  });
  expect(applied(engine)).toHaveLength(0);
  await act(async () => {
    fireEvent.pointerUp(keys, { clientX: 336, clientY: 5 });
  });
  expect(applied(engine)).toHaveLength(1);
  expect(applied(engine)[0]).toMatchObject({
    edits: [
      { MoveKeys: { on: "curves", channel: ARM, frames: [24], by: 3 } },
      { MoveKeys: { on: "curves", channel: HEAD, frames: [12], by: 3 } },
    ],
  });
  await act(async () => {
    fireEvent.keyDown(screen.getByLabelText("Timeline editor"), { key: "Delete" });
  });
  expect(applied(engine).at(-1)).toMatchObject({
    edits: [
      { DeleteKeys: { on: "curves", channel: ARM, frames: [27] } },
      { DeleteKeys: { on: "curves", channel: HEAD, frames: [15] } },
    ],
  });
});

test("add_curve_lists_the_rigs_unkeyed_channels_and_keys_one_at_the_playhead", async () => {
  const { engine } = await text();
  await act(async () => {
    fireEvent.pointerDown(screen.getByRole("slider", { name: "Scrub" }), { clientX: 12 * 11 });
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Curves menu" }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitem", { name: "Add Curve…" }));
  });
  const list = await screen.findByRole("listbox", { name: "Channels" });
  expect(
    within(list)
      .getAllByRole("option")
      .map((o) => o.textContent),
  ).toEqual(["arm.rotation.x"]);
  await act(async () => {
    fireEvent.click(within(list).getByRole("option", { name: "arm.rotation.x" }));
  });
  expect(applied(engine).at(-1)).toMatchObject({
    edits: [{ SetKeys: { on: "curves", channel: "arm.rotation.x", keys: [{ frame: 10, value: 0 }] } }],
  });
  expect(engine.called("rig.read").at(-1)).toEqual({ path: "assets/hero.rig.ron" });
  document.body.innerHTML = "";
  await openAnim(WALK, { curves: CURVES });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Curves menu" }));
  });
  expect(screen.getByRole("menuitem", { name: "Add Curve…" }).getAttribute("aria-disabled")).toBe("true");
});

async function editCurve() {
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: `Curve ${ARM} menu` }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitem", { name: "Edit Curve" }));
  });
  await act(async () => undefined);
  return screen.getByRole("img", { name: `Curve ${ARM}` });
}

test("the_curve_editor_draws_what_anim_curve_sample_returns", async () => {
  const { engine } = await text();
  await editCurve();
  const asked = engine.called("anim.curve_sample").at(-1);
  expect(asked?.["keys"]).toEqual(CURVES[ARM]);
  const d = screen.getByTestId("curve-path").getAttribute("d") ?? "";
  const ys = [...d.matchAll(/[ML][\d.-]+,([\d.-]+)/g)].map((m) => m[1]);
  expect(ys.length).toBeGreaterThan(100);
  // The fake engine answers a flat 7, though the keys rise to 90: the line is the engine's.
  expect(new Set(ys).size).toBe(1);
});

test("curve_keys_drag_reshape_and_take_tangents", async () => {
  const { engine } = await text();
  const svg = await editCurve();
  const key = screen.getByRole("button", { name: `Key ${ARM} at 24` });
  await act(async () => {
    fireEvent.pointerDown(key, { button: 0, clientX: 300, clientY: 50 });
  });
  await act(async () => {
    fireEvent.pointerMove(svg, { clientX: 324, clientY: 20 });
  });
  await act(async () => {
    fireEvent.pointerUp(svg, { clientX: 324, clientY: 20 });
  });
  const moved = applied(engine).at(-1)?.["edits"] as Record<string, Record<string, unknown>>[];
  expect(moved[0]).toEqual({ DeleteKeys: { on: "curves", channel: ARM, frames: [24] } });
  const set = moved[1]?.["SetKeys"] as { keys: { frame: number; value: number }[] };
  expect(set.keys[0]?.frame).toBe(26);
  expect(set.keys[0]?.value).toBeGreaterThan(90);

  await act(async () => {
    fireEvent.contextMenu(screen.getByRole("button", { name: `Key ${ARM} at 24` }), { clientX: 5, clientY: 5 });
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: /Linear/ }));
  });
  expect(applied(engine).at(-1)).toMatchObject({
    edits: [{ SetKeyShape: { channel: ARM, frames: [24], interp: "Linear" } }],
  });

  await click(screen.getByRole("button", { name: `Key ${ARM} at 24` }));
  const out = screen.getByRole("button", { name: `Out tangent of ${ARM} at 24` });
  await act(async () => {
    fireEvent.pointerDown(out, { button: 0 });
  });
  await act(async () => {
    fireEvent.pointerMove(svg, { clientX: 340, clientY: 0 });
  });
  await act(async () => {
    fireEvent.pointerUp(svg, { clientX: 340, clientY: 0 });
  });
  const tangent = applied(engine).at(-1)?.["edits"] as { SetKeyShape: { tangent: { User: [number, number] } } }[];
  const [inSlope, outSlope] = tangent[0]?.SetKeyShape.tangent.User ?? [0, 0];
  expect(outSlope).toBeGreaterThan(0);
  expect(inSlope).toBe(outSlope);
});

test("enter_keys_the_edited_curve_at_the_playhead_with_its_value", async () => {
  const { engine } = await text();
  await editCurve();
  await act(async () => {
    fireEvent.pointerDown(screen.getByRole("slider", { name: "Scrub" }), { clientX: 12 * 31 });
  });
  await act(async () => {
    fireEvent.keyDown(screen.getByLabelText("Timeline editor"), { key: "Enter" });
  });
  expect(engine.called("anim.curve_sample")).toContainEqual({ keys: CURVES[ARM], frames: [30] });
  expect(applied(engine).at(-1)).toMatchObject({
    edits: [{ SetKeys: { channel: ARM, keys: [{ frame: 30, value: 7 }] } }],
  });
});

async function setValue(value: string) {
  const field = screen.getByRole("textbox", { name: "Value" });
  await act(async () => {
    fireEvent.change(field, { target: { value } });
  });
  await act(async () => {
    fireEvent.keyDown(field, { key: "Enter" });
  });
}

test("a_previewed_control_value_renders_and_key_commits_it", async () => {
  const { engine } = await text();
  await act(async () => {
    fireEvent.click(screen.getByText(HEAD));
  });
  await act(async () => undefined);
  expect(screen.getByLabelText(`Channel ${HEAD}`).textContent).toContain("Value");
  const key = screen.getByRole("button", { name: /^Key$/ });
  expect(key).toHaveProperty("disabled", true);
  await setValue("0.25");
  expect(engine.called("anim.render").at(-1)?.["controls"]).toEqual({ [HEAD]: 0.25 });
  expect(engine.called("anim.key_set")).toHaveLength(0);
  expect(key).toHaveProperty("disabled", false);
  await act(async () => {
    fireEvent.click(key);
  });
  expect(engine.called("anim.key_set").at(-1)).toEqual({
    path: WAVE,
    target: "curves",
    keys: [{ channel: HEAD, frame: 0, value: 0.25 }],
    actor: "human:local",
  });
  // A preview left unkeyed is dropped when the playhead moves on.
  await setValue("0.5");
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Step Forward" }));
  });
  expect(engine.called("anim.render").at(-1)?.["controls"]).toBeUndefined();
});

test("auto_key_keys_each_change_and_imported_clips_cannot_key", async () => {
  const { engine } = await text();
  await act(async () => {
    fireEvent.click(screen.getByText(HEAD));
  });
  const auto = screen.getByRole("button", { name: /Auto Key/ });
  await act(async () => {
    fireEvent.click(auto);
  });
  expect(auto.getAttribute("aria-pressed")).toBe("true");
  await setValue("2");
  expect(engine.called("anim.key_set").at(-1)).toMatchObject({ keys: [{ channel: HEAD, frame: 0, value: 2 }] });
  document.body.innerHTML = "";
  await openAnim(WALK, { curves: CURVES });
  expect(screen.getByRole("button", { name: /Auto Key/ })).toHaveProperty("disabled", true);
});
