// Shared set-up for the animation editor's unit tests (M20): a fake engine serving one model's
// clips, skeleton and renders, a stepped requestAnimationFrame, and opening an editor tab.
import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, vi } from "vitest";

import { EngineClient } from "../../../src/api/client";
import { AnimEditor } from "../../../src/anim/AnimEditor";
import type { SkeletonBone } from "../../../src/anim/skeleton";
import { EditorSession } from "../../../src/engine/session";
import { FakeEngine, type Handler, oneEntity } from "./engine";

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;

export const WALK = "asset:m1#clip/walk";
export const WAVE = "assets/anim/clips/wave.clip.ron";
const PNG = { mime_type: "image/png", data_base64: "AAAA" };

export const bone = (name: string, parent?: number): SkeletonBone => ({
  name,
  parent: parent ?? null,
  translation: [0, 1, 0],
  rotation: [0, 0, 90],
  scale: [1, 1, 1],
});
/** pelvis → spine → (neck → head, arm_r → hand_r), pelvis → leg_l. */
export const BONES = [
  bone("pelvis"),
  bone("spine", 0),
  bone("neck", 1),
  bone("head", 2),
  bone("arm_r", 1),
  bone("hand_r", 4),
  bone("leg_l", 0),
];

/** What a test clip holds beyond its header. */
export interface ClipParts {
  tracks?: string[];
  events?: { name: string; index: number; frame: number; track: string }[];
  curves?: Record<string, { frame: number; value: number; interp?: string; tangent?: unknown }[]>;
  /** Bone layer channels (20.8). */
  layers?: Record<string, { frame: number; value: number }[]>;
  /** The bones the clip animates and their parts (default: head's rotation). */
  bones?: { bone: string; parts: string[] }[];
  rig?: string;
}

/** The rig file the fake project holds (`asset:r1`), and its animatable channels. */
export const RIG = "asset:r1";
export const RIG_CHANNELS = [
  { channel: "arm.rotation.x", value: 0 },
  { channel: "arm.rotation.z", value: 0 },
  { channel: "head.value", value: 1 },
];

/** `anim.clip_get` for a 48-frame, 30 fps clip. */
export const clipInfo = (imported: boolean, notifies: ClipParts = {}) => ({
  kind: imported ? "imported" : "text",
  read_only: imported,
  rate: 30,
  frames: 48,
  looping: imported ? null : true,
  tracks: notifies.tracks ?? ["1"],
  events: notifies.events ?? [],
  curves: notifies.curves ?? {},
  rig: notifies.rig ?? null,
  layers: notifies.layers ?? {},
  bones: (notifies.bones ?? [{ bone: "head", parts: ["rotation"] }]).map((b) => ({
    bone: b.bone,
    parts: b.parts.map((part) => ({ part, keys: [0] })),
  })),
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

/** Runs `count` animation frames, 1/60 s apart. */
export async function runFrames(count: number) {
  for (let i = 0; i < count; i++) {
    now += 1000 / 60;
    const due = frames;
    frames = [];
    await act(async () => due.forEach((cb) => cb(now)));
  }
}

/** Opens an editor tab on `clip`; `extra` handlers replace the defaults. */
export async function openAnim(clip: string, notifies: ClipParts = {}, extra: Record<string, Handler> = {}) {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "anim.clip_get": (p) => clipInfo(String(p["clip"]).startsWith("asset:"), notifies),
    "anim.clips": () => ({ clips: CLIPS }),
    "anim.skeleton": () => ({ skin: "asset:m1#skin/0", bones: BONES }),
    "anim.clip_apply": () => ({ path: WAVE, written: true }),
    "project.files": () => ({
      files: [
        { path: "assets/m.glb", kind: "model", size: 1, asset: "m1", importer: "gltf" },
        { path: "assets/c.glb", kind: "model", size: 1, asset: "c1", importer: "gltf" },
        { path: "assets/hero.rig.ron", kind: "rig", size: 1, asset: "r1", importer: "rig" },
      ],
    }),
    "rig.read": () => ({ rig: null, diagnostics: [], channels: RIG_CHANNELS }),
    "anim.key_set": () => ({ path: WAVE }),
    // Not playback's curve: a flat 7, so a test can tell the drawn line came from here.
    "anim.curve_sample": (p) => ({ values: (p["frames"] as number[]).map(() => 7) }),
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
    ...extra,
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const opened: string[] = [];
  render(<AnimEditor session={session} clip={clip} shown onOpenClip={(c) => opened.push(c)} />);
  await screen.findByRole("toolbar", { name: "Animation toolbar" });
  await act(async () => undefined);
  return { engine, opened };
}
