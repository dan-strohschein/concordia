// The keyboard while the game plays (M23b): a click in the picture gives the game the keys, and
// Esc, a click elsewhere, another tab or stopping gives them back.
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { gameKey, HeldKeys, isShortcut } from "../../src/viewport/gameKeys";
import { Viewport } from "../../src/viewport/Viewport";
import { FakeEngine } from "./support/engine";

vi.mock("@tauri-apps/api/core", () => ({ invoke: () => Promise.resolve() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));

class FakeResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = FakeResizeObserver as unknown as typeof ResizeObserver;

const VIEW = { eye: [0, 2, 5], target: [0, 0, 0], projection: { Perspective: { fov_y: 1, near: 0.1, far: 100 } } };
const LABEL = /Keys go to the game/;

async function mount(world: "edit" | "play" = "play") {
  const engine = new FakeEngine({
    "session.open": () => ({}),
    "events.subscribe": () => ({}),
    "viewport.navigate": () => ({ view: VIEW }),
    "viewport.overlays": () => ({ layers: [] }),
    "viewport.pick": () => ({ entity: null }),
    "capture.screenshot": () => ({ image: { mime_type: "image/png", data_base64: "AA==" } }),
    "input.inject": () => ({ accepted: 1, next_tick: 1 }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const ui = (w: "edit" | "play", active = true) => (
    <>
      <input aria-label="Elsewhere" />
      <Viewport
        session={session}
        world={w}
        selected={undefined}
        onSelect={() => {}}
        grid
        onToggleGrid={() => {}}
        active={active}
      />
    </>
  );
  const view = render(ui(world));
  await waitFor(() => expect(engine.called("viewport.navigate").length).toBeGreaterThan(0));
  const heard = () =>
    engine
      .called("input.inject")
      .flatMap((c) => (c as { events: { event: { Key: { key: string; pressed: boolean; echo?: boolean } } }[] }).events)
      .map(({ event: { Key: k } }) => `${k.key} ${k.echo ? "echo" : k.pressed ? "down" : "up"}`);
  const show = (w: "edit" | "play", active = true) => view.rerender(ui(w, active));
  const picture = screen.getByTestId("viewport");
  return { heard, show, picture };
}

const press = (code: string, key: string, more: object = {}) =>
  fireEvent.keyDown(document.body, { code, key, ...more });
const letGo = (code: string, key: string) => fireEvent.keyUp(document.body, { code, key });
const moveTool = () => screen.getByRole("button", { name: "Move" });

test("browser_codes_become_the_engines_keys", () => {
  const codes = ["KeyW", "Digit2", "F3", "ArrowUp", "Space", "ShiftLeft", "NumpadEnter"];
  expect(codes.map(gameKey)).toEqual(["W", "Digit2", "F3", "ArrowUp", "Space", "ShiftLeft", "NumpadEnter"]);
  expect(["F13", "Numpad1", "MetaLeft", "Fn", ""].map(gameKey)).toEqual(Array(5).fill(undefined));
});

test("shortcuts_are_the_editors_with_command_or_with_ctrl_where_there_is_no_command_key", () => {
  const key = (code: string, metaKey = false, ctrlKey = false) => ({ code, metaKey, ctrlKey });
  expect(isShortcut(key("KeyS", true), true)).toBe(true);
  expect(isShortcut(key("KeyS", false, true), true)).toBe(false);
  expect(isShortcut(key("KeyS", false, true), false)).toBe(true);
  // Ctrl on its own is a game key everywhere.
  expect(isShortcut(key("ControlLeft", false, true), false)).toBe(false);
});

test("every_press_ends_once_and_a_repeat_is_an_echo", () => {
  const held = new HeldKeys();
  held.down("W");
  expect(held.down("W")).toEqual({ Key: { key: "W", pressed: true, echo: true } });
  expect(held.up("W")).toEqual({ Key: { key: "W", pressed: false } });
  expect(held.up("W")).toBeUndefined();
  held.down("A");
  expect(held.clear()).toEqual([{ Key: { key: "A", pressed: false } }]);
  expect(held.clear()).toEqual([]);
});

test("the_game_hears_keys_only_after_a_click_in_its_picture", async () => {
  const { heard, picture } = await mount();
  press("Digit2", "2");
  expect(heard()).toEqual([]);
  expect(screen.queryByText(LABEL)).toBeNull();
  fireEvent.mouseDown(picture);
  expect(screen.queryByText(LABEL)).not.toBeNull();
  press("KeyW", "w");
  letGo("KeyW", "w");
  await waitFor(() => expect(heard()).toEqual(["W down", "W up"]));
  // W went to the game alone: the editor's Move tool stays off.
  expect(moveTool().getAttribute("aria-pressed")).toBe("false");
});

test("escape_gives_the_keys_back_and_the_game_never_hears_it", async () => {
  const { heard, picture } = await mount();
  fireEvent.mouseDown(picture);
  press("KeyD", "d");
  press("Escape", "Escape");
  expect(screen.queryByText(LABEL)).toBeNull();
  // The held key is let go, so nobody walks on for ever.
  await waitFor(() => expect(heard()).toEqual(["D down", "D up"]));
  press("KeyW", "w");
  expect(moveTool().getAttribute("aria-pressed")).toBe("true");
  expect(heard()).toHaveLength(2);
});

test("a_click_or_focus_elsewhere_gives_the_keys_back", async () => {
  const { picture } = await mount();
  fireEvent.mouseDown(picture);
  fireEvent.mouseDown(moveTool());
  expect(screen.queryByText(LABEL)).toBeNull();
  fireEvent.mouseDown(picture);
  expect(screen.queryByText(LABEL)).not.toBeNull();
  act(() => screen.getByLabelText("Elsewhere").focus());
  expect(screen.queryByText(LABEL)).toBeNull();
});

test("stopping_or_another_tab_gives_the_keys_back_until_the_next_click", async () => {
  const { show, picture } = await mount();
  for (const away of [() => show("edit"), () => show("play", false)]) {
    fireEvent.mouseDown(picture);
    expect(screen.queryByText(LABEL)).not.toBeNull();
    away();
    expect(screen.queryByText(LABEL)).toBeNull();
    show("play");
    expect(screen.queryByText(LABEL)).toBeNull();
  }
});

test("a_command_shortcut_stays_with_the_editor_and_lets_go_of_held_keys", async () => {
  const { heard, picture } = await mount();
  const editor = vi.fn();
  window.addEventListener("keydown", editor);
  fireEvent.mouseDown(picture);
  press("KeyA", "a");
  expect(editor).not.toHaveBeenCalled();
  press("KeyS", "s", { metaKey: true });
  expect(editor).toHaveBeenCalledTimes(1);
  await waitFor(() => expect(heard()).toEqual(["A down", "A up"]));
  window.removeEventListener("keydown", editor);
});

test("while_the_scene_is_edited_a_click_leaves_the_keys_with_the_editor", async () => {
  const { heard, picture } = await mount("edit");
  fireEvent.mouseDown(picture);
  press("KeyW", "w");
  expect(screen.queryByText(LABEL)).toBeNull();
  expect(moveTool().getAttribute("aria-pressed")).toBe("true");
  expect(heard()).toEqual([]);
});
