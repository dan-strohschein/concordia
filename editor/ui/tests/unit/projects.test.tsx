// Projects in the editor (ADR-0382; M18 18.13): the start screen, the Project menu's Open, Recent
// and Close, and the loading dialog while the editor relaunches on another project.
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { vi } from "vitest";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { RecentProjects, RecentScenes } from "../../src/files/recent";
import { parseProjectPicked, type ProjectShell } from "../../src/shell/projectShell";
import { StartScreen } from "../../src/shell/StartScreen";
import { parseEngineStatus, waitForEngine } from "../../src/shell/startup";
import { useProjectMenu } from "../../src/shell/useProjectMenu";
import { FakeEngine, oneEntity } from "./support/engine";

class MemoryStore {
  data = new Map<string, string>();
  getItem(k: string) {
    return this.data.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.data.set(k, v);
  }
}

function shell(picked?: string | Error) {
  return {
    pick: vi.fn(() => (picked instanceof Error ? Promise.reject(picked) : Promise.resolve(picked))),
    switchTo: vi.fn(() => Promise.resolve()),
  } satisfies ProjectShell;
}

test("recent_projects_are_kept_apart_from_recent_scenes", () => {
  const store = new MemoryStore();
  new RecentScenes(store).add("scenes/a.scene.ron");
  const projects = new RecentProjects(store);
  projects.add("/games/one");
  projects.add("/games/two");
  projects.add("/games/one");
  expect(new RecentProjects(store).list()).toEqual(["/games/one", "/games/two"]);
  expect(new RecentScenes(store).list()).toEqual(["scenes/a.scene.ron"]);
});

test("no_project_open_is_a_status_and_ends_the_wait", async () => {
  expect(parseEngineStatus({ state: "no_project" })).toEqual({ state: "no_project" });
  await expect(waitForEngine(() => Promise.resolve({ state: "no_project" }), 1)).resolves.toEqual({
    state: "no_project",
  });
});

test("the_picked_project_is_checked_at_the_boundary", () => {
  expect(parseProjectPicked(null)).toBeUndefined();
  expect(parseProjectPicked("/games/one")).toBe("/games/one");
  expect(() => parseProjectPicked(3)).toThrow(/project picker/);
});

test("the_start_screen_opens_a_recent_project_behind_a_loading_screen", async () => {
  const store = new MemoryStore();
  new RecentProjects(store).add("/games/m2-lamplight");
  const s = shell();
  render(<StartScreen shell={s} recent={new RecentProjects(store)} />);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /m2-lamplight/ }));
    await Promise.resolve();
  });
  expect(screen.getByRole("status").textContent).toMatch(/Opening m2-lamplight/);
  expect(s.switchTo).toHaveBeenCalledWith("/games/m2-lamplight");
});

test("the_start_screen_opens_a_picked_folder_and_says_why_one_is_refused", async () => {
  const s = shell("/games/new");
  const first = render(<StartScreen shell={s} recent={new RecentProjects(new MemoryStore())} />);
  expect(screen.getByText(/No recent projects/)).toBeTruthy();
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Open Project…" }));
    await Promise.resolve();
  });
  expect(s.switchTo).toHaveBeenCalledWith("/games/new");
  first.unmount();
  const refused = shell(new Error("/tmp is not a Concordia project (it has no concordia.toml)"));
  render(<StartScreen shell={refused} recent={new RecentProjects(new MemoryStore())} />);
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Open Project…" }));
    await Promise.resolve();
  });
  expect(screen.getByRole("alert").textContent).toMatch(/not a Concordia project/);
  expect(refused.switchTo).not.toHaveBeenCalled();
});

async function projectMenu(mayClose: boolean, picked?: string) {
  const engine = new FakeEngine({
    ...oneEntity({ translation: [0, 0, 0] }),
    "project.info": () => ({ name: "m1-physics-stack", root: "/games/m1-physics-stack" }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const store = new MemoryStore();
  new RecentProjects(store).add("/games/m2-lamplight");
  const s = shell(picked);
  const guard = vi.fn(() => Promise.resolve(mayClose));
  const hook = renderHook(() => useProjectMenu(session, guard, s, store));
  return { ...hook, s, guard, store };
}

const item = (menu: { items: readonly unknown[] }, label: RegExp) => {
  const found = menu.items.find(
    (i): i is { label: string; run: () => void } =>
      typeof i === "object" && i !== null && label.test((i as { label: string }).label),
  );
  if (found === undefined) throw new Error(`no ${label} in the Project menu`);
  return found;
};

test("the_project_menu_records_this_project_and_lists_the_others", async () => {
  const { result, store } = await projectMenu(true);
  await waitFor(() => expect(new RecentProjects(store).list()[0]).toBe("/games/m1-physics-stack"));
  const labels = result.current.menu.items.map((i) => (typeof i === "object" ? i.label : i));
  expect(labels).toEqual(expect.arrayContaining(["Open Project…", "Open Recent: m2-lamplight", "Close Project"]));
  expect(labels).not.toContain("Open Recent: m1-physics-stack");
});

test("switching_projects_asks_about_unsaved_changes_then_shows_the_loading_dialog", async () => {
  const { result, s } = await projectMenu(true);
  await act(async () => {
    item(result.current.menu, /Open Recent: m2-lamplight/).run();
    await Promise.resolve();
  });
  render(<>{result.current.overlay}</>);
  expect(screen.getByRole("status").textContent).toMatch(/Opening m2-lamplight/);
  expect(s.switchTo).toHaveBeenCalledWith("/games/m2-lamplight");
});

test("closing_the_project_goes_to_the_start_screen_unless_cancelled", async () => {
  const cancelled = await projectMenu(false);
  await act(async () => {
    item(cancelled.result.current.menu, /Close Project/).run();
    await Promise.resolve();
  });
  expect(cancelled.s.switchTo).not.toHaveBeenCalled();
  expect(cancelled.result.current.overlay).toBeNull();
  const closing = await projectMenu(true);
  await act(async () => {
    item(closing.result.current.menu, /Close Project/).run();
    await Promise.resolve();
  });
  expect(closing.guard).toHaveBeenCalled();
  expect(closing.s.switchTo).toHaveBeenCalledWith(undefined);
});

test("open_project_picks_a_folder_then_switches", async () => {
  const { result, s } = await projectMenu(true, "/games/picked");
  await act(async () => {
    item(result.current.menu, /^Open Project…$/).run();
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(s.switchTo).toHaveBeenCalledWith("/games/picked");
});
