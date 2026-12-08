// The Notifies group (M20 20.6): the pure timeline model (frame ↔ pixel, zoom, ticks, lanes, snap,
// drag targets, flashing) and the timeline in the editor: drag saves once on release, scrubbing,
// the track and notify menus, keys and Details, on text and imported clips.
import { act, fireEvent, screen, within } from "@testing-library/react";
import { expect, test } from "vitest";

import {
  dragTarget,
  fitScale,
  frameAt,
  frameToPx,
  justFired,
  lanes,
  MAX_PX_PER_FRAME,
  moveEdits,
  nextTrackName,
  pxToFrame,
  rulerTicks,
  snapFrame,
  zoomAround,
} from "../../src/anim/timeline/model";
import { openAnim, runFrames, WALK, WAVE } from "./support/anim";

const row = (name: string, frame: number, track = "1", index = 0) => ({ name, index, frame, track });

test("frames_and_pixels_round_trip_and_zoom_keeps_the_anchor", () => {
  const s = fitScale(48, 600);
  expect(frameToPx(s, 0)).toBeCloseTo(12);
  expect(frameToPx(s, 48)).toBeCloseTo(588);
  for (const f of [0, 1.5, 17, 48]) expect(pxToFrame(s, frameToPx(s, f))).toBeCloseTo(f, 9);
  const z = zoomAround(s, 4, 300);
  expect(pxToFrame(z, 300)).toBeCloseTo(pxToFrame(s, 300), 9);
  expect(z.pxPerFrame).toBeCloseTo(s.pxPerFrame * 4);
  expect(zoomAround(s, 1e9, 0).pxPerFrame).toBe(MAX_PX_PER_FRAME);
  expect(zoomAround(s, Number.NaN, 0)).toBe(s);
  expect(fitScale(0, 600)).toEqual({ pxPerFrame: 1, offset: 0 });
});

test("snapping_holds_frames_inside_the_clip_and_ticks_stay_apart", () => {
  expect(snapFrame(4.4, 48)).toBe(4);
  expect(snapFrame(4.6, 48)).toBe(5);
  expect(snapFrame(4.4, 48, false)).toBe(4.4);
  expect(snapFrame(-3, 48)).toBe(0);
  expect(snapFrame(99, 48)).toBe(48);
  expect(snapFrame(Number.NaN, 48)).toBe(0);
  const s = fitScale(48, 600);
  const ticks = rulerTicks(s, 600, 48);
  expect(ticks[0]).toBe(0);
  expect(ticks.at(-1)).toBeLessThanOrEqual(48);
  for (let i = 1; i < ticks.length; i++)
    expect(((ticks[i] as number) - (ticks[i - 1] as number)) * s.pxPerFrame).toBeGreaterThanOrEqual(48);
  expect(frameAt(0.51, 30, 48, true)).toBe(15);
  expect(frameAt(0.51, 30, 48, false)).toBeCloseTo(15.3);
});

test("lanes_drag_targets_and_move_edits", () => {
  const events = [row("a", 3), row("b", 5, "Feet"), row("c", 7, "gone")];
  expect(lanes(["1", "Feet"], events).map((l) => [l.track, l.notifies.map((n) => n.name)])).toEqual([
    ["1", ["a", "c"]],
    ["Feet", ["b"]],
  ]);
  const s = fitScale(48, 600);
  const tracks = ["1", "Feet", "Hands"];
  expect(dragTarget(row("a", 3), 60, 1.2, s, tracks, 48)).toEqual({ frame: 8, track: "Feet" });
  expect(dragTarget(row("a", 3), -999, -5, s, tracks, 48)).toEqual({ frame: 0, track: "1" });
  expect(dragTarget(row("a", 3), 9999, 9, s, tracks, 48)).toEqual({ frame: 48, track: "Hands" });
  expect(dragTarget(row("a", 3), 5, 0, s, tracks, 48, false).frame).toBeCloseTo(3 + 5 / 12);
  expect(moveEdits(row("a", 3), { frame: 3, track: "1" })).toEqual([]);
  expect(moveEdits(row("a", 3), { frame: 8, track: "1" })).toEqual([{ MoveEvent: { name: "a", index: 0, frame: 8 } }]);
  expect(moveEdits(row("a", 3), { frame: 3, track: "Feet" })).toEqual([
    { MoveEvent: { name: "a", index: 0, track: "Feet" } },
  ]);
  expect(nextTrackName(["1", "3"])).toBe("2");
  expect(nextTrackName([])).toBe("1");
});

test("a_notify_flashes_just_after_the_playhead_crosses_it_even_across_the_loop", () => {
  expect(justFired(10, 10.5, 7.5, 48, true)).toBe(true);
  expect(justFired(10, 20, 7.5, 48, true)).toBe(false);
  expect(justFired(10, 9, 7.5, 48, true)).toBe(false);
  expect(justFired(46, 2, 7.5, 48, true)).toBe(true);
  expect(justFired(46, 2, 7.5, 48, false)).toBe(false);
});

const FOOT = { tracks: ["1", "2"], events: [row("footstep", 10)] };
const notify = (name: string) => screen.getByRole("listitem", { name: new RegExp(`^${name} at`) });
const applied = (engine: { called: (m: string) => Record<string, unknown>[] }) => engine.called("anim.clip_apply");

async function menu(target: HTMLElement, item: RegExp) {
  await act(async () => {
    fireEvent.contextMenu(target, { clientX: 5, clientY: 5 });
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitem", { name: item }));
  });
}

async function answer(label: string, text: string) {
  const box = screen.getByRole("textbox", { name: label });
  await act(async () => {
    fireEvent.change(box, { target: { value: text } });
  });
  await act(async () => {
    fireEvent.submit(box);
  });
}

test("a_drag_saves_once_on_release_however_far_it_moves", async () => {
  const { engine } = await openAnim(WAVE, FOOT);
  const n = notify("footstep");
  await act(async () => {
    fireEvent.pointerDown(n, { button: 0, clientX: 100, clientY: 10 });
    for (let i = 1; i <= 50; i++) fireEvent.pointerMove(n, { clientX: 100 + i, clientY: 10 + i * 0.44 });
  });
  expect(applied(engine)).toHaveLength(0);
  expect(n.getAttribute("data-dragging")).toBe("true");
  await act(async () => {
    fireEvent.pointerUp(n, { clientX: 160, clientY: 32 });
  });
  expect(applied(engine)).toHaveLength(1);
  expect(applied(engine)[0]).toMatchObject({
    clip: WAVE,
    edits: [{ MoveEvent: { name: "footstep", index: 0, frame: 15, track: "2" } }],
    actor: "human:local",
  });
  // A click (no movement) only selects it, and Details shows it.
  await act(async () => {
    fireEvent.pointerDown(n, { button: 0, clientX: 100, clientY: 10 });
  });
  await act(async () => {
    fireEvent.pointerUp(n, { clientX: 101, clientY: 10 });
  });
  expect(applied(engine)).toHaveLength(1);
  expect(n.getAttribute("aria-selected")).toBe("true");
  expect(screen.getByLabelText("Notify footstep").textContent).toContain("0.333 s");
});

test("scrubbing_seeks_and_add_notify_lands_at_the_playhead", async () => {
  const { engine } = await openAnim(WAVE);
  await act(async () => {
    fireEvent.pointerDown(screen.getByRole("slider", { name: "Scrub" }), { clientX: 12 * 21 });
  });
  expect(screen.getByLabelText("Frame").textContent).toBe("20 / 48");
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Track 1 menu" }));
  });
  expect(screen.getByRole("menuitem", { name: /Add Notify State/ }).getAttribute("aria-disabled")).toBe("true");
  expect(screen.getByRole("menuitem", { name: /Remove Notify Track/ }).getAttribute("aria-disabled")).toBe("true");
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitem", { name: "Add Notify…" }));
  });
  await answer("Notify name", "  ");
  expect(screen.getByRole("dialog", { name: "Add Notify" }).textContent).toContain("can't be empty");
  await answer("Notify name", "footstep");
  expect(applied(engine).at(-1)).toMatchObject({ edits: [{ AddEvent: { name: "footstep", frame: 20, track: "1" } }] });
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("the_notify_menu_moves_renames_deletes_copies_and_pastes", async () => {
  const { engine } = await openAnim(WAVE, FOOT);
  await menu(notify("footstep"), /Notify Frame/);
  await answer("Frame", "30.5");
  expect(screen.getByRole("dialog").textContent).toContain("whole frame");
  await answer("Frame", "30");
  expect(applied(engine).at(-1)).toMatchObject({ edits: [{ MoveEvent: { name: "footstep", index: 0, frame: 30 } }] });
  await menu(notify("footstep"), /Replace with Notify/);
  await answer("Notify name", "stomp");
  expect(applied(engine).at(-1)).toMatchObject({
    edits: [{ RenameEvent: { name: "footstep", index: 0, to: "stomp" } }],
  });
  await menu(notify("footstep"), /^Copy/);
  await menu(screen.getByRole("list", { name: "Notify track 2" }), /^Paste/);
  expect(applied(engine).at(-1)).toMatchObject({ edits: [{ AddEvent: { name: "footstep", frame: 0, track: "2" } }] });
  await menu(notify("footstep"), /^Delete/);
  expect(applied(engine).at(-1)).toMatchObject({ edits: [{ RemoveEvent: { name: "footstep", index: 0 } }] });
});

test("the_track_menu_adds_inserts_renames_and_removes_tracks", async () => {
  const { engine } = await openAnim(WAVE, FOOT);
  const head = within(screen.getByLabelText("Notifies timeline"));
  await menu(head.getByText("2"), /^Add Notify Track/);
  expect(applied(engine).at(-1)).toMatchObject({ edits: [{ AddTrack: { name: "3" } }] });
  await menu(head.getByText("2"), /^Insert Notify Track/);
  expect(applied(engine).at(-1)).toMatchObject({ edits: [{ AddTrack: { name: "3", at: 1 } }] });
  await menu(head.getByText("2"), /^Rename Notify Track/);
  await answer("Track name", "Feet");
  expect(applied(engine).at(-1)).toMatchObject({ edits: [{ RenameTrack: { name: "2", to: "Feet" } }] });
  await menu(head.getByText("2"), /^Remove Notify Track/);
  expect(applied(engine).at(-1)).toMatchObject({ edits: [{ RemoveTrack: { name: "2" } }] });
});

test("an_imported_clips_notifies_are_edited_in_place_to_any_time", async () => {
  const { engine } = await openAnim(WALK, FOOT);
  await menu(notify("footstep"), /Notify Begin Time/);
  await answer("Seconds", "0.51");
  expect(applied(engine).at(-1)).toMatchObject({
    clip: WALK,
    edits: [{ MoveEvent: { name: "footstep", index: 0, frame: 15.3 } }],
  });
  await menu(notify("footstep"), /Notify Begin Time/);
  await answer("Seconds", "9");
  expect(screen.getByRole("dialog").textContent).toContain("Enter 0–1.6");
});

test("delete_and_copy_paste_keys_work_on_the_selected_notify", async () => {
  const { engine } = await openAnim(WAVE, FOOT);
  const n = notify("footstep");
  await act(async () => {
    fireEvent.pointerDown(n, { button: 0, clientX: 1, clientY: 1 });
  });
  await act(async () => {
    fireEvent.pointerUp(n, { clientX: 1, clientY: 1 });
  });
  const timeline = screen.getByLabelText("Notifies timeline");
  await act(async () => {
    fireEvent.keyDown(timeline, { key: "c", ctrlKey: true });
  });
  await act(async () => {
    fireEvent.keyDown(timeline, { key: "v", ctrlKey: true });
  });
  expect(applied(engine).at(-1)).toMatchObject({ edits: [{ AddEvent: { name: "footstep", frame: 0, track: "1" } }] });
  await act(async () => {
    fireEvent.keyDown(timeline, { key: "Delete" });
  });
  expect(applied(engine).at(-1)).toMatchObject({ edits: [{ RemoveEvent: { name: "footstep", index: 0 } }] });
});

test("a_notify_flashes_when_playback_crosses_it", async () => {
  await openAnim(WAVE, FOOT);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Play Forward" }));
  });
  expect(notify("footstep").getAttribute("data-fired")).toBe("false");
  await runFrames(22); // ≈ frame 11
  expect(notify("footstep").getAttribute("data-fired")).toBe("true");
  await runFrames(20); // ≈ frame 21
  expect(notify("footstep").getAttribute("data-fired")).toBe("false");
});
