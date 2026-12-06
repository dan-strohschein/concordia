// Sound (ADR-0380; M18 18.4): quiet synthesized cues, mostly for the crew. A fake AudioContext.
import { act, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { EDITOR_ACTOR, EditorSession } from "../../src/engine/session";
import { COMMIT_GAP_MS, SoundBindings } from "../../src/sound/bindings";
import { CueContext } from "../../src/sound/context";
import { CUES, type CueName } from "../../src/sound/cues";
import { soundMenuItems } from "../../src/sound/menu";
import { type AudioLike, SoundPlayer } from "../../src/sound/player";
import { DEFAULT_SOUND, loadSound, saveSound, type SoundSettings } from "../../src/sound/settings";
import { useSound } from "../../src/sound/useSound";
import { Button } from "../../src/ui/Button";
import { FakeEngine, RpcFailure } from "./support/engine";

/** Records every oscillator started and the peak gain each was given. */
class FakeAudio implements AudioLike {
  state: "suspended" | "running" = "suspended";
  currentTime = 0;
  destination = {};
  started: { type: string; frequency: number; peak: number }[] = [];
  resume() {
    this.state = "running";
    return Promise.resolve();
  }
  createOscillator() {
    let out = { peak: 0 };
    const osc = {
      type: "sine",
      frequency: {
        value: 0,
        setValueAtTime: (v: number) => void (osc.frequency.value = v),
        exponentialRampToValueAtTime: () => undefined,
      },
      connect: (node: { peak?: number }) => void (out = node as { peak: number }),
      start: () => this.started.push({ type: osc.type, frequency: osc.frequency.value, peak: out.peak }),
      stop: () => undefined,
    };
    return osc;
  }
  createGain() {
    const node = {
      peak: 0,
      gain: {
        setValueAtTime: () => undefined,
        linearRampToValueAtTime: (v: number) => void (node.peak = v),
        exponentialRampToValueAtTime: () => undefined,
      },
      connect: () => undefined,
    };
    return node;
  }
}

class MemoryStore {
  data = new Map<string, string>();
  getItem(k: string) {
    return this.data.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.data.set(k, v);
  }
}

function player(settings: SoundSettings = DEFAULT_SOUND) {
  const audio = new FakeAudio();
  const make = vi.fn(() => audio);
  const p = new SoundPlayer(make, settings);
  return { audio, make, p };
}

test("nothing_plays_before_the_first_user_gesture", () => {
  const { audio, make, p } = player();
  expect(p.play("escalate")).toBe(false);
  expect(make).not.toHaveBeenCalled();
  p.unlock();
  expect(make).toHaveBeenCalledOnce();
  expect(audio.state).toBe("running");
  expect(p.play("escalate")).toBe(true);
  expect(audio.started).toHaveLength(CUES.escalate.length);
  p.unlock();
  expect(make).toHaveBeenCalledOnce();
});

test("interface_ticks_are_off_by_default", () => {
  expect(DEFAULT_SOUND).toEqual({ enabled: true, volume: 0.6, ticks: false });
  const { p } = player();
  p.unlock();
  expect(p.play("click")).toBe(false);
  expect(p.play("hover")).toBe(false);
  for (const cue of ["agent", "escalate", "commit", "play", "stop", "confirm", "refused"] as CueName[])
    expect(p.play(cue)).toBe(true);
  const ticking = player({ ...DEFAULT_SOUND, ticks: true });
  ticking.p.unlock();
  expect(ticking.p.play("click")).toBe(true);
});

test("volume_scales_every_tone", () => {
  const loud = player({ ...DEFAULT_SOUND, volume: 1 });
  const soft = player({ ...DEFAULT_SOUND, volume: 0.5 });
  for (const { p } of [loud, soft]) {
    p.unlock();
    p.play("play");
  }
  const tone = CUES.play[0];
  expect(loud.audio.started[0]?.peak).toBeCloseTo(tone?.g ?? -1);
  expect(soft.audio.started[0]?.peak).toBeCloseTo((tone?.g ?? -1) / 2);
  expect(loud.audio.started[0]?.frequency).toBe(tone?.f);
});

test("muted_settings_play_nothing_and_persist", () => {
  const store = new MemoryStore();
  expect(loadSound(store)).toEqual(DEFAULT_SOUND);
  saveSound(store, { ...DEFAULT_SOUND, enabled: false, volume: 0.3 });
  const loaded = loadSound(store);
  expect(loaded).toEqual({ enabled: false, volume: 0.3, ticks: false });
  const { p, audio } = player(loaded);
  p.unlock();
  expect(p.play("escalate")).toBe(false);
  expect(audio.started).toHaveLength(0);
});

test("bad_stored_settings_fall_back_to_defaults", () => {
  const store = new MemoryStore();
  store.setItem("concordia.sound", "{not json");
  expect(loadSound(store)).toEqual(DEFAULT_SOUND);
  store.setItem("concordia.sound", JSON.stringify({ enabled: "yes", volume: 7, ticks: true }));
  expect(loadSound(store)).toEqual({ enabled: true, volume: 1, ticks: true });
  expect(loadSound(undefined)).toEqual(DEFAULT_SOUND);
  expect(() => saveSound(store, { ...DEFAULT_SOUND, volume: Number.NaN })).toThrow(RangeError);
});

function bindings() {
  let now = 0;
  const played: CueName[] = [];
  const b = new SoundBindings(
    (c) => played.push(c),
    () => now,
  );
  return { b, played, at: (ms: number) => (now = ms) };
}

const agentEdit = { topic: "edit", actor: "agent:level-designer#1", entities: ["e1"] };

test("agent_commits_are_rate_limited", () => {
  const { b, played, at } = bindings();
  for (let i = 0; i < 10; i++) {
    at(i * 100);
    b.event(agentEdit);
  }
  expect(played).toEqual(["commit"]);
  at(900 + COMMIT_GAP_MS);
  b.event(agentEdit);
  expect(played).toEqual(["commit", "commit"]);
  b.event({ topic: "edit", actor: EDITOR_ACTOR, entities: ["e1"] });
  expect(played).toHaveLength(2);
});

test("escalation_plays_even_while_commits_are_limited", () => {
  const { b, played } = bindings();
  b.event(agentEdit);
  b.event({ topic: "studio", kind: "question_escalated", actor: "agent:artist#1", question: "Q-1", reason: "budget" });
  b.event(agentEdit);
  expect(played).toEqual(["commit", "escalate"]);
});

test("engine_events_map_to_cues", () => {
  const { b, played } = bindings();
  b.event({ topic: "sim", method: "sim.play" });
  b.event({ topic: "sim", method: "sim.step" });
  b.event({ topic: "sim", method: "sim.stop" });
  const changed = (actor: string, status: [string, string]) => ({
    topic: "studio",
    kind: "task_changed",
    actor,
    task: "T-1",
    changes: { status },
  });
  b.event(changed("agent:artist#1", ["todo", "in_progress"]));
  b.event(changed(EDITOR_ACTOR, ["todo", "in_progress"]));
  b.event(changed("agent:artist#1", ["in_review", "done"]));
  b.event({ topic: "studio", kind: "task_review", actor: EDITOR_ACTOR, task: "T-1", approved: true });
  b.event({ topic: "studio", kind: "task_review", actor: EDITOR_ACTOR, task: "T-1", approved: false });
  b.event({ topic: "studio", kind: "task_comment", actor: "agent:artist#1", task: "T-1", text: "hi" });
  b.refused();
  expect(played).toEqual(["play", "stop", "agent", "confirm", "confirm", "refused"]);
});

test("a_refused_editor_call_is_reported", async () => {
  const engine = new FakeEngine({
    "session.open": () => ({}),
    "events.subscribe": () => ({}),
    "entity.despawn": () => {
      throw new RpcFailure(-32001, "locked");
    },
    "scene.info": () => {
      throw new RpcFailure(-32002, "no scene");
    },
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const refused = vi.fn();
  const stop = session.onRefused(refused);
  await expect(session.call("entity.despawn", { entity: "e1", actor: EDITOR_ACTOR })).rejects.toThrow("locked");
  expect(refused).toHaveBeenCalledOnce();
  // A read the editor makes in the background isn't the crew's action: no cue.
  await expect(session.call("scene.info")).rejects.toThrow("no scene");
  expect(refused).toHaveBeenCalledOnce();
  stop();
  await expect(session.call("entity.despawn", { entity: "e1", actor: EDITOR_ACTOR })).rejects.toThrow();
  expect(refused).toHaveBeenCalledOnce();
});

test("buttons_tick_through_the_cue_context", () => {
  const cue = vi.fn();
  render(
    <CueContext.Provider value={cue}>
      <Button>Save</Button>
    </CueContext.Provider>,
  );
  const button = screen.getByRole("button", { name: "Save" });
  fireEvent.pointerEnter(button);
  fireEvent.click(button);
  expect(cue.mock.calls.map((c) => c[0])).toEqual(["hover", "click"]);
});

test("the_editor_hook_unlocks_on_a_gesture_and_sounds_engine_events", async () => {
  const engine = new FakeEngine({ "session.open": () => ({}), "events.subscribe": () => ({}) });
  const session = await EditorSession.open(new EngineClient(engine));
  const audio = new FakeAudio();
  const store = new MemoryStore();
  const { result } = renderHook(() => useSound(session, () => audio, store));
  act(() => engine.event({ topic: "sim", method: "sim.play" }));
  expect(audio.started).toHaveLength(0);
  fireEvent.pointerDown(window);
  act(() => engine.event({ topic: "sim", method: "sim.play" }));
  expect(audio.started).toHaveLength(CUES.play.length);
  // Settings apply at once and persist.
  act(() => result.current.setSettings({ ...result.current.settings, enabled: false }));
  act(() => engine.event({ topic: "sim", method: "sim.stop" }));
  expect(audio.started).toHaveLength(CUES.play.length);
  expect(loadSound(store).enabled).toBe(false);
});

test("the_editor_menu_holds_the_sound_settings", () => {
  const set = vi.fn();
  const items = soundMenuItems(DEFAULT_SOUND, set);
  const item = (label: string) => {
    const found = items.find((i) => i !== "separator" && i.label === label);
    if (found === undefined || found === "separator") throw new Error(`no ${label}`);
    return found;
  };
  expect(item("Sound").checked).toBe(true);
  expect(item("Interface ticks").checked).toBe(false);
  expect(item("Volume: medium").checked).toBe(true);
  expect(item("Volume: low").checked).toBe(false);
  item("Sound").run();
  expect(set).toHaveBeenLastCalledWith({ ...DEFAULT_SOUND, enabled: false });
  item("Interface ticks").run();
  expect(set).toHaveBeenLastCalledWith({ ...DEFAULT_SOUND, ticks: true });
  item("Volume: high").run();
  expect(set).toHaveBeenLastCalledWith({ ...DEFAULT_SOUND, volume: 1 });
  // Volume items are off while sound is.
  const muted = soundMenuItems({ ...DEFAULT_SOUND, enabled: false }, set);
  expect(muted.filter((i) => i !== "separator" && i.enabled === false)).toHaveLength(4);
});
