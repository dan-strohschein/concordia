// The Animation Sequence editor's shell (M20 20.4): the layout and toolbar, the imported clip's
// banner and Create Editable Copy, the transport driving the clock, one render in flight while
// playing, splitters, re-reads on edits, and the FileSystem opening clips.
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { AnimEditor } from "../../src/anim/AnimEditor";
import { EditorSession } from "../../src/engine/session";
import { FileSystem } from "../../src/files/FileSystem";
import { FakeEngine, RpcFailure, SILENT, oneEntity } from "./support/engine";

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;

const WALK = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";
const WAVE = "assets/anim/clips/wave.clip.ron";
const MODEL_FILE = "assets/characters/mannequin.glb";
const PNG = { mime_type: "image/png", data_base64: "AAAA" };

const clipInfo = (imported: boolean) => ({
  kind: imported ? "imported" : "text",
  read_only: imported,
  path: imported ? null : WAVE,
  asset: imported ? WALK : null,
  rate: 30,
  frames: 48,
  looping: imported ? null : true,
  rig: null,
  tracks: ["1"],
  events: [],
  curves: {},
  layers: {},
  source: null,
  preview_mesh: null,
  bones: [{ bone: "hips", parts: [{ part: "rotation", keys: [0, 48] }] }],
  samples: [],
});

const CLIPS = [
  { name: "walk", clip: WALK, kind: "imported", file: MODEL_FILE, frames: 48, rate: 30 },
  { name: "idle", clip: WALK.replace("walk", "idle"), kind: "imported", file: MODEL_FILE, frames: 60, rate: 30 },
  { name: "wave", clip: WAVE, kind: "text", file: WAVE, frames: 48, rate: 30 },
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

/** Runs the waiting animation frames `count` times, `ms` apart. */
async function runFrames(count: number, ms = 1000 / 60) {
  for (let i = 0; i < count; i++) {
    now += ms;
    const due = frames;
    frames = [];
    await act(async () => due.forEach((cb) => cb(now)));
  }
}

async function setup(clip: string, more: Record<string, (p: Record<string, unknown>) => unknown> = {}) {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "anim.clip_get": (p) => clipInfo(String(p["clip"]).startsWith("asset:")),
    "anim.clips": () => ({ clips: CLIPS }),
    "anim.render": () => ({ image: PNG, width: 4, height: 4, frame: 0, frames: 48, rate: 30, joints: [], stats: {} }),
    "anim.clip_copy": (p) => ({ path: p["path"], rate: 30, frames: 48, bones: 9 }),
    ...more,
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const opened: string[] = [];
  render(<AnimEditor session={session} clip={clip} shown onOpenClip={(c) => opened.push(c)} />);
  await screen.findByRole("toolbar", { name: "Animation toolbar" });
  return { engine, opened };
}

const frameText = () => screen.getByLabelText("Frame").textContent;

test("an_imported_clip_shows_the_read_only_banner_and_copies_on_request", async () => {
  const { engine, opened } = await setup(WALK, {
    "anim.clip_copy": (p) => {
      if (p["path"] === "assets/characters/walk.clip.ron")
        throw new RpcFailure(-32602, "assets/characters/walk.clip.ron already exists; pick a new path");
      return { path: p["path"], rate: 30, frames: 48, bones: 9 };
    },
  });
  const banner = await screen.findByRole("note");
  expect(banner.textContent).toContain("walk is imported from assets/characters/mannequin.glb");
  await act(async () => {
    fireEvent.click(within(banner).getByRole("button", { name: "Create Editable Copy" }));
  });
  const copies = engine.called("anim.clip_copy");
  expect(copies.map((c) => c["path"])).toEqual([
    "assets/characters/walk.clip.ron",
    "assets/characters/walk_2.clip.ron",
  ]);
  expect(copies[1]).toMatchObject({ clip: WALK, actor: "human:local" });
  expect(opened).toEqual(["assets/characters/walk_2.clip.ron"]);
  expect((screen.getByRole("button", { name: /Reimport Animation/ }) as HTMLButtonElement).disabled).toBe(false);
});

test("a_text_clip_has_no_banner_and_unbuilt_commands_are_greyed", async () => {
  await setup(WAVE);
  expect(screen.queryByRole("note")).toBeNull();
  const disabled = (name: RegExp) => (screen.getByRole("button", { name }) as HTMLButtonElement).disabled;
  expect(disabled(/Create Editable Copy/)).toBe(true);
  expect(disabled(/Reimport Animation/)).toBe(true);
  expect(disabled(/^Key$/)).toBe(true);
  expect((screen.getByRole("radio", { name: "Blueprint" }) as HTMLButtonElement).disabled).toBe(true);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Create Asset/ }));
  });
  const items = screen.getAllByRole("menuitem");
  expect(items.map((i) => i.textContent)).toEqual([
    "Animation",
    "Pose Asset",
    "Montage",
    "Blend Space",
    "Blend Space 1D",
    "Aim Offset",
  ]);
  expect(items.every((i) => i.getAttribute("aria-disabled") === "true" && i.title === "Not yet")).toBe(true);
  expect(screen.getByRole("textbox", { name: "Number of Frames" })).toHaveProperty("value", "48");
  expect(screen.getByRole("button", { name: /Record/ })).toHaveProperty("disabled", true);
});

test("the_transport_plays_pauses_steps_loops_and_jumps", async () => {
  await setup(WAVE);
  expect(frameText()).toBe("0 / 48");
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Play Forward" }));
  });
  await runFrames(31); // half a second at 60 Hz: 15 frames at 30 fps
  expect(Number(frameText()?.split(" ")[0])).toBeCloseTo(15, 0);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Step Forward" }));
  });
  expect(frameText()).toBe("16 / 48");
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "To End" }));
  });
  expect(frameText()).toBe("48 / 48");
  const loop = screen.getByRole("button", { name: "Loop" });
  expect(loop.getAttribute("aria-pressed")).toBe("true");
  expect(loop.getAttribute("data-loop")).toBe("on");
  await act(async () => {
    fireEvent.click(loop);
  });
  expect(loop.getAttribute("aria-pressed")).toBe("false");
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Play Reverse" }));
  });
  await runFrames(200); // past the start without loop: stops at 0
  expect(frameText()).toBe("0 / 48");
  expect(screen.getByRole("button", { name: "Play Reverse" })).toBeTruthy();
  await act(async () => {
    fireEvent.keyDown(screen.getByLabelText(`Animation: ${WAVE}`), { key: "ArrowRight" });
  });
  expect(frameText()).toBe("1 / 48");
});

test("playing_keeps_one_render_in_flight_and_skips_frames_instead_of_lagging", async () => {
  const { engine } = await setup(WAVE, { "anim.render": () => SILENT });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Play Forward" }));
  });
  await runFrames(60);
  expect(Number(frameText()?.split(" ")[0])).toBeGreaterThan(25); // the clock runs on
  expect(engine.called("anim.render")).toHaveLength(1); // the stuck frame holds the rest back
});

test("each_frame_asks_for_the_clip_at_the_clock", async () => {
  const { engine } = await setup(WAVE);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Step Forward" }));
  });
  const last = engine.called("anim.render").at(-1);
  expect(last).toMatchObject({ clip: WAVE, frame: 1, frames: 1, overlays: { bones: true } });
});

test("edits_re_read_the_clip_and_splitters_move_and_persist", async () => {
  const { engine } = await setup(WAVE);
  const reads = engine.called("anim.clip_get").length;
  await act(async () => engine.event({ topic: "edit", label: "anim.clip_apply" }));
  expect(engine.called("anim.clip_get").length).toBe(reads + 1);
  const left = screen.getByRole("separator", { name: "Resize the left panel" });
  expect(left.getAttribute("aria-valuenow")).toBe("240");
  await act(async () => {
    fireEvent.keyDown(left, { key: "ArrowRight" });
  });
  expect(left.getAttribute("aria-valuenow")).toBe("256");
  expect(localStorage.getItem("concordia.split.anim.left")).toBe("256");
  for (let i = 0; i < 40; i++) fireEvent.keyDown(left, { key: "ArrowRight" });
  expect(left.getAttribute("aria-valuenow")).toBe("520");
  const timeline = screen.getByRole("separator", { name: "Resize the timeline" });
  await act(async () => {
    fireEvent.keyDown(timeline, { key: "ArrowUp" });
  });
  expect(timeline.getAttribute("aria-valuenow")).toBe("236");
});

test("the_filesystem_opens_clip_files_and_lists_a_models_clips", async () => {
  const files = [
    { path: MODEL_FILE, kind: "model", size: 1, asset: "m1", importer: "gltf" },
    { path: WAVE, kind: "other", size: 1, asset: "c1", importer: "clip" },
  ];
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "project.files": () => ({ files }),
    "anim.clips": () => ({ clips: CLIPS }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const opened: string[] = [];
  render(<FileSystem session={session} onOpenScene={() => undefined} onOpenClip={(c) => opened.push(c)} />);
  const caret = await screen.findByRole("button", { name: "Show mannequin.glb's animations" });
  await act(async () => {
    fireEvent.click(caret);
  });
  expect(screen.getByRole("treeitem", { name: "idle" })).toBeTruthy();
  await act(async () => {
    fireEvent.doubleClick(screen.getByText("walk"));
    fireEvent.doubleClick(screen.getByText("wave.clip.ron"));
  });
  expect(opened).toEqual([WALK, WAVE]);
});
