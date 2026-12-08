// Loading first, then the engine (ADR-0382; M18 18.12): the page shows a loading screen and asks
// the shell's `engine_status` until the engine is ready, then connects.
import { render, screen } from "@testing-library/react";
import { vi } from "vitest";

import { LoadingScreen } from "../../src/shell/Loading";
import { parseEngineStatus, waitForEngine } from "../../src/shell/startup";

test("the_shells_status_is_checked_at_the_boundary", () => {
  expect(parseEngineStatus({ state: "starting", project: "Lamplight" })).toEqual({
    state: "starting",
    project: "Lamplight",
  });
  expect(parseEngineStatus({ state: "ready", url: "ws://x", native: true, native_input: false })).toEqual({
    state: "ready",
    url: "ws://x",
    native: true,
    native_input: false,
  });
  expect(parseEngineStatus({ state: "failed", error: "no concordia.toml" })).toEqual({
    state: "failed",
    error: "no concordia.toml",
  });
  expect(() => parseEngineStatus({ state: "ready", url: 4 })).toThrow(/engine status/);
  expect(() => parseEngineStatus("ready")).toThrow(/engine status/);
});

test("waiting_asks_until_the_engine_is_ready", async () => {
  const answers = [
    { state: "starting", project: "p" },
    { state: "starting", project: "p" },
    { state: "ready", url: "ws://e", native: false, native_input: false },
  ];
  const status = vi.fn(() => Promise.resolve(answers.shift()));
  const ready = await waitForEngine(status, 1);
  expect(ready).toMatchObject({ state: "ready", url: "ws://e" });
  expect(status).toHaveBeenCalledTimes(3);
});

test("waiting_fails_with_the_engines_reason", async () => {
  const status = vi.fn(() => Promise.resolve({ state: "failed", error: "project: no concordia.toml" }));
  await expect(waitForEngine(status, 1)).rejects.toThrow("project: no concordia.toml");
});

test("the_loading_screen_names_the_project_and_shows_a_failure", () => {
  const { rerender } = render(<LoadingScreen project="m2-lamplight" />);
  expect(screen.getByRole("status").textContent).toMatch(/Opening m2-lamplight/);
  rerender(<LoadingScreen project="m2-lamplight" error="project: no concordia.toml" />);
  expect(screen.getByRole("alert").textContent).toMatch(/no concordia.toml/);
  expect(screen.queryByRole("status")).toBeNull();
});
