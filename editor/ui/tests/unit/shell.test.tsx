// The window frame in Nightfall (ADR-0380; M18 18.5): title bar, run toolbar and its playing state.
import { fireEvent, render, screen } from "@testing-library/react";
import { vi } from "vitest";

import { RunToolbar } from "../../src/shell/RunToolbar";
import { TitleBar } from "../../src/shell/TitleBar";
import { workingAgents } from "../../src/workspace/presence";

test("working_agents_counts_each_agent_once", () => {
  const t = (status: string, assignee: string | null) => ({ status, assignee });
  expect(
    workingAgents([
      t("in_progress", "agent:artist#1"),
      t("in_progress", "agent:artist#1"),
      t("in_progress", "agent:level-designer#1"),
      t("in_progress", "human:local"),
      t("todo", "agent:gameplay#1"),
      t("in_progress", null),
    ]),
  ).toBe(2);
});

test("the_run_toolbar_keeps_its_titles_and_runs_each_command", () => {
  const run = vi.fn();
  render(<RunToolbar playing={false} onRun={run} />);
  for (const [title, method] of [
    ["Play", "sim.play"],
    ["Pause", "sim.pause"],
    ["Step 1 tick", "sim.step"],
    ["Stop", "sim.stop"],
  ] as const) {
    fireEvent.click(screen.getByTitle(title));
    expect(run).toHaveBeenLastCalledWith(method);
  }
  expect(screen.getByRole("toolbar", { name: "Run" }).getAttribute("data-state")).toBe("editing");
  expect(screen.queryByRole("status", { name: "Simulation running" })).toBeNull();
});

test("the_run_toolbar_shows_the_playing_state", () => {
  render(<RunToolbar playing={true} onRun={() => {}} />);
  expect(screen.getByRole("toolbar", { name: "Run" }).getAttribute("data-state")).toBe("playing");
  expect(screen.getByTitle("Play").getAttribute("aria-pressed")).toBe("true");
  expect(screen.getByRole("status", { name: "Simulation running" })).toBeTruthy();
});

test("the_title_bar_shows_the_scene_agents_and_questions", () => {
  const { rerender } = render(
    <TitleBar menus={[]} sceneFile="quarry_ridge.scene.ron" agents={3} questions={1} error={undefined}>
      <span>run</span>
    </TitleBar>,
  );
  expect(screen.getByText("CONCORDIA")).toBeTruthy();
  expect(screen.getByText("quarry_ridge.scene.ron")).toBeTruthy();
  const chip = screen.getByText("3 agents working");
  expect(chip.closest("[data-agent]")).not.toBeNull();
  expect(screen.getByLabelText("1 escalated question").textContent).toBe("1 question");
  rerender(
    <TitleBar menus={[]} sceneFile={undefined} agents={1} questions={0} error="save failed">
      <span>run</span>
    </TitleBar>,
  );
  expect(screen.getByText("1 agent working")).toBeTruthy();
  expect(screen.queryByLabelText(/escalated question/)).toBeNull();
  expect(screen.getByRole("alert").textContent).toBe("save failed");
  rerender(
    <TitleBar menus={[]} sceneFile={undefined} agents={0} questions={2} error={undefined}>
      <span>run</span>
    </TitleBar>,
  );
  expect(screen.queryByText(/agents? working/)).toBeNull();
  expect(screen.getByLabelText("2 escalated questions").textContent).toBe("2 questions");
});
