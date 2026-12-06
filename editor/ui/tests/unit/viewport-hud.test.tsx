// The viewport in Nightfall (M18 18.7): a tool group with icons, a View menu with checks, and a HUD
// that names the projection and who (which agent) is editing the scene.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { StatusBar } from "../../src/shell/StatusBar";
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

async function mount(grid = true) {
  const engine = new FakeEngine({
    "session.open": () => ({}),
    "events.subscribe": () => ({}),
    "viewport.navigate": () => ({ view: VIEW }),
    "viewport.overlays": () => ({ layers: ["bounds"] }),
    "capture.screenshot": () => ({ image: { mime_type: "image/png", data_base64: "AA==" } }),
    "render.stats": () => ({ frame: null }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const toggleGrid = vi.fn();
  render(
    <Viewport
      session={session}
      world="edit"
      selected={undefined}
      onSelect={() => {}}
      grid={grid}
      onToggleGrid={toggleGrid}
      active
    />,
  );
  await waitFor(() => expect(engine.called("viewport.navigate").length).toBeGreaterThan(0));
  return { engine, toggleGrid };
}

test("tools_are_one_group_of_icon_buttons_with_the_current_one_pressed", async () => {
  await mount();
  const tools = screen.getByRole("group", { name: "Tools" });
  const move = within(tools).getByRole("button", { name: "Move" });
  expect(move.querySelector("[data-icon='move']")).not.toBeNull();
  expect(move.getAttribute("title")).toBe("Move (W)");
  expect(within(tools).getByRole("button", { name: "Select" }).getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(move);
  expect(move.getAttribute("aria-pressed")).toBe("true");
});

test("the_view_menu_checks_the_display_mode_grid_and_layers", async () => {
  const { toggleGrid } = await mount();
  const open = () => fireEvent.click(screen.getByRole("button", { name: "View options" }));
  open();
  const menu = screen.getByRole("menu", { name: "Viewport view" });
  expect(within(menu).getByRole("menuitemcheckbox", { name: /Lit/ }).getAttribute("aria-checked")).toBe("true");
  expect(within(menu).getByRole("menuitemcheckbox", { name: /Grid/ }).getAttribute("aria-checked")).toBe("true");
  await waitFor(() => expect(within(menu).getByRole("menuitemcheckbox", { name: /bounds/ })).toBeTruthy());
  fireEvent.click(within(menu).getByRole("menuitemcheckbox", { name: /Wireframe/ }));
  expect(screen.queryByRole("menu", { name: "Viewport view" })).toBeNull();
  open();
  expect(screen.getByRole("menuitemcheckbox", { name: /Wireframe/ }).getAttribute("aria-checked")).toBe("true");
  expect(screen.getByRole("menuitemcheckbox", { name: /Lit/ }).getAttribute("aria-checked")).toBe("false");
  fireEvent.click(screen.getByRole("menuitemcheckbox", { name: /Grid/ }));
  expect(toggleGrid).toHaveBeenCalledOnce();
});

test("the_hud_names_the_projection", async () => {
  await mount();
  const hud = screen.getByRole("status", { name: "Viewport" });
  expect(hud.textContent).toContain("Perspective");
});

test("the_hud_names_the_agent_editing_the_scene_and_not_the_human", async () => {
  const { engine } = await mount();
  await act(async () => {
    engine.event({ topic: "edit", actor: "human:local", entities: ["e1"] });
    await Promise.resolve();
  });
  expect(screen.queryByText(/human:local/)).toBeNull();
  await act(async () => {
    engine.event({ topic: "edit", actor: "agent:level-designer#2", entities: ["e1"] });
    await Promise.resolve();
  });
  const chip = screen.getByText(/agent:level-designer#2/).closest("[data-agent]");
  expect(chip?.getAttribute("data-agent")).toBe("true");
});

// M18 18.7b, at the author's request: the render stats live in the window's status bar, which frees
// the viewport toolbar for tools.
test("render_stats_are_in_the_status_bar_not_the_viewport_toolbar", async () => {
  await mount();
  expect(within(screen.getByRole("toolbar", { name: "Viewport tools" })).queryByRole("status")).toBeNull();
});

test("the_status_bar_shows_the_last_frames_cost", async () => {
  const engine = new FakeEngine({
    "session.open": () => ({}),
    "events.subscribe": () => ({}),
    "render.stats": () => ({
      frame: { draws: 14, culled: 0, triangles: 168, cpu_ms: 2.5, gpu_ms: 1.25, memory_bytes: 1048576 },
    }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  render(<StatusBar session={session} />);
  const bar = screen.getByRole("contentinfo", { name: "Status bar" });
  await waitFor(() =>
    expect(within(bar).getByRole("status", { name: "Render stats" }).textContent).toContain("14 draws"),
  );
});
