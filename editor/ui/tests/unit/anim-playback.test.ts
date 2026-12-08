// The Sequence editor's clock and splitter (M20 20.4): pure functions, no engine.
import { expect, test } from "vitest";

import { clipName, copyPath, isClipRef, isImportedRef, orbit, renderParams, zoom } from "../../src/anim/clip";
import {
  pause,
  place,
  play,
  type Playback,
  seek,
  setSpeed,
  STOPPED,
  step,
  tick,
  toEnd,
  toggleLoop,
  toStart,
} from "../../src/anim/playback";
import { transportKey } from "../../src/anim/Transport";
import { clampSize, loadSize, type SizeStore } from "../../src/ui/Splitter";
import { INITIAL, openTab, tabId } from "../../src/workspace/tabs";

const T = { rate: 30, frames: 48 };
const at = (frame: number, more: Partial<Playback> = {}): Playback => ({ ...STOPPED, frame, ...more });

test("playing_advances_time_times_speed_and_reverse_runs_backwards", () => {
  const p = play(at(0), 1, T);
  expect(tick(p, 0.5, T).frame).toBeCloseTo(15);
  expect(tick(setSpeed(p, 2), 0.5, T).frame).toBeCloseTo(30);
  expect(tick(setSpeed(p, 0.5), 0.5, T).frame).toBeCloseTo(7.5);
  expect(tick(play(at(30), -1, T), 0.5, T).frame).toBeCloseTo(15);
  expect(tick(at(5), 1, T)).toEqual(at(5)); // paused: nothing moves
});

test("looping_wraps_both_ways_and_a_one_shot_stops_at_its_end", () => {
  expect(tick(play(at(40), 1, T), 0.5, T).frame).toBeCloseTo(7);
  expect(tick(play(at(5), -1, T), 0.5, T).frame).toBeCloseTo(38);
  const once = play(at(40, { loop: false }), 1, T);
  const ended = tick(once, 1, T);
  expect(ended).toMatchObject({ frame: 48, playing: false });
  expect(tick(play(at(5, { loop: false }), -1, T), 1, T)).toMatchObject({ frame: 0, playing: false });
  expect(play(ended, 1, T).frame).toBe(0); // playing again from the end starts over
});

test("stepping_lands_on_whole_frames_and_pauses", () => {
  const playing = play(at(12.6), 1, T);
  expect(step(playing, 1, T)).toMatchObject({ frame: 13, playing: false });
  expect(step(playing, -1, T)).toMatchObject({ frame: 12, playing: false });
  expect(step(at(12), 1, T).frame).toBe(13);
  expect(step(at(12), -1, T).frame).toBe(11);
  expect(step(at(47), 1, T).frame).toBe(0); // looping wraps (frame 48 is frame 0)
  expect(step(at(48, { loop: false }), 1, T).frame).toBe(48);
  expect(step(at(0, { loop: false }), -1, T).frame).toBe(0);
  expect(step(at(0), -1, T).frame).toBe(47);
});

test("the_ends_seek_speed_and_loop_controls_hold_their_limits", () => {
  expect(toStart(play(at(20), 1, T))).toMatchObject({ frame: 0, playing: false });
  expect(toEnd(at(3), T).frame).toBe(48);
  expect(seek(at(0), 99, T).frame).toBe(48);
  expect(seek(at(0), -3, T).frame).toBe(0);
  expect(setSpeed(at(0), 100).speed).toBe(10);
  expect(setSpeed(at(0), 0).speed).toBe(0.1);
  expect(setSpeed(at(0), Number.NaN).speed).toBe(1);
  expect(toggleLoop(at(0)).loop).toBe(false);
  expect(pause(play(at(0), 1, T)).playing).toBe(false);
  expect(place(Number.NaN, T, true)).toBe(0);
  expect(tick(play(at(3), 1, T), 1, { rate: 0, frames: 48 }).frame).toBe(3); // bad timing: stays
  expect(tick(play(at(3), 1, T), -1, T).frame).toBe(3);
});

test("the_transport_keys_play_pause_and_step", () => {
  expect(transportKey(" ", at(3), T)).toMatchObject({ playing: true, direction: 1 });
  expect(transportKey(" ", play(at(3), 1, T), T)).toMatchObject({ playing: false });
  expect(transportKey("ArrowRight", at(3), T)?.frame).toBe(4);
  expect(transportKey("ArrowLeft", at(3), T)?.frame).toBe(2);
  expect(transportKey("x", at(3), T)).toBeUndefined();
});

test("splitter_sizes_clamp_and_load_from_the_store", () => {
  expect(clampSize(50, 100, 400)).toBe(100);
  expect(clampSize(999, 100, 400)).toBe(400);
  expect(clampSize(Number.NaN, 100, 400)).toBe(100);
  const saved = new Map<string, string>([["concordia.split.anim.left", "300"]]);
  const store: SizeStore = { getItem: (k) => saved.get(k) ?? null, setItem: (k, v) => saved.set(k, v) };
  expect(loadSize(store, "anim.left", 200, 100, 400)).toBe(300);
  expect(loadSize(store, "anim.right", 200, 100, 400)).toBe(200);
  saved.set("concordia.split.anim.left", "junk");
  expect(loadSize(store, "anim.left", 200, 100, 400)).toBe(200);
  saved.set("concordia.split.anim.left", "9999");
  expect(loadSize(store, "anim.left", 200, 100, 400)).toBe(400);
});

test("anim_tabs_open_clip_files_and_imported_clips_only", () => {
  const ref = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";
  expect(isClipRef("assets/anim/wave.clip.ron")).toBe(true);
  expect(isClipRef(ref)).toBe(true);
  expect(isImportedRef(ref)).toBe(true);
  expect(isClipRef("assets/anim/wave.ron")).toBe(false);
  expect(isClipRef("asset:abc#mesh/0")).toBe(false);
  const w = openTab(INITIAL, { kind: "anim", clip: ref });
  expect(w.active).toBe(`anim:${ref}`);
  expect(tabId({ kind: "anim", clip: "a.clip.ron" })).toBe("anim:a.clip.ron");
  expect(openTab(INITIAL, { kind: "anim", clip: "nope.txt" })).toBe(INITIAL);
  expect(openTab(w, { kind: "anim", clip: ref }).tabs).toHaveLength(2); // already open: shown
  expect(clipName(ref)).toBe("walk");
  expect(clipName("assets/anim/wave.clip.ron")).toBe("wave");
  expect(copyPath(ref, "assets/characters/mannequin.glb")).toBe("assets/characters/walk.clip.ron");
  expect(copyPath("asset:x#clip/Run Fast!", undefined)).toBe("assets/anim/clips/Run_Fast_.clip.ron");
});

test("render_params_clamp_sizes_and_quick_frames_render_once", () => {
  const p = renderParams({
    clip: "a.clip.ron",
    frame: 3.5,
    view: { yaw: 10, pitch: 5 },
    width: 4000,
    height: 2,
    quick: true,
    selected: "hand_r",
  });
  expect(p).toMatchObject({ clip: "a.clip.ron", frame: 3.5, width: 2048, height: 16, frames: 1 });
  expect(p.overlays).toEqual({ bones: true, selected: "hand_r" });
  expect(p.distance).toBeUndefined();
  const settled = renderParams({
    clip: "a.clip.ron",
    frame: 0,
    view: { yaw: 0, pitch: 0, distance: 4 },
    width: 512,
    height: 512,
    quick: false,
    mesh: "asset:m1",
    scene: { lighting: "night", background: "checker", floor: false, bones: false },
  });
  expect(settled).toMatchObject({ frames: 4, distance: 4, mesh: "asset:m1", lighting: "night", floor: false });
  expect(settled.overlays).toEqual({ bones: false });
  expect(orbit({ yaw: 0, pitch: 0 }, 10, 1000).pitch).toBe(89);
  expect(orbit({ yaw: 0, pitch: 0 }, 10, 0).yaw).toBe(356);
  expect(zoom({ yaw: 0, pitch: 0 }, -1e6).distance).toBe(0.2);
  expect(zoom({ yaw: 0, pitch: 0, distance: 3 }, 1e6).distance).toBe(100);
});
