// The right docks in Nightfall (M18 18.8): axis-coloured fields, component sections as strips, Team
// Questions as a proper dock, and native controls themed inside every dock.
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { EngineClient } from "../../src/api/client";
import { EditorSession } from "../../src/engine/session";
import { Inspector } from "../../src/inspector/Inspector";
import { TeamDesk } from "../../src/questions/TeamQuestions";
import { type Question, useTeamQuestions } from "../../src/questions/questions";
import { axis } from "../../src/theme/tokens";
import { FakeEngine, oneEntity } from "./support/engine";

async function inspector() {
  const engine = new FakeEngine(oneEntity({ translation: [1, 2, 3] }));
  const session = await EditorSession.open(new EngineClient(engine));
  render(<Inspector session={session} entity="e1" />);
  await screen.findByLabelText("Translation x");
}

test("vector_fields_take_the_axis_colours_from_the_theme", async () => {
  await inspector();
  for (const a of ["x", "y", "z"] as const) {
    const style = screen.getByLabelText(`Translation ${a}`).getAttribute("style") ?? "";
    expect(style).toContain(`var(--c-${axis[a]})`);
  }
});

test("component_sections_open_on_a_header_strip_with_a_themed_remove", async () => {
  await inspector();
  const section = screen.getByRole("group", { name: "Transform" });
  expect(section.querySelector("summary")?.classList.contains("cn-section")).toBe(true);
  const remove = within(section).getByRole("button", { name: "Remove Transform" });
  expect(remove.classList.contains("cn-iconbtn")).toBe(true);
  expect(remove.querySelector("[data-icon='close']")).not.toBeNull();
});

const T0 = 1_763_500_000_000;
const question = (id: string, status: Question["status"]): Question => ({
  id,
  from: "agent:level-designer#1",
  to: "human",
  task: null,
  refs: [],
  text: `question ${id}?`,
  asked_ms: T0,
  status,
  ...(status === "escalated" ? { escalation: { by: "agent:director#1", reason: "design call", ms: T0 } } : {}),
});

function Desk({ session, onOpenTab }: { session: EditorSession; onOpenTab?: () => void }) {
  const team = useTeamQuestions(session);
  return <TeamDesk session={session} team={team} shown onReveal={() => {}} onOpenTab={onOpenTab} />;
}

test("team_questions_is_a_dock_with_a_header_and_status_marked_threads", async () => {
  const engine = new FakeEngine({
    "session.open": () => ({}),
    "events.subscribe": () => ({}),
    "studio.questions": () => ({ questions: [question("Q-1", "escalated"), question("Q-2", "open")], next: 1 }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  render(<Desk session={session} />);
  await act(async () => {
    await new Promise((r) => setTimeout(r, 0));
  });
  const dock = screen.getByRole("region", { name: "Team Questions dock" });
  expect(dock.classList.contains("cn-dock")).toBe(true);
  expect(dock.querySelector(".cn-dock-header h2")?.textContent).toBe("Team Questions");
  expect(dock.querySelector(".cn-dock-header .cn-badge")?.getAttribute("aria-label")).toBe("1 escalated question");
  const status = (id: string) => dock.querySelector(`[data-question='${id}']`)?.getAttribute("data-status");
  expect(status("Q-1")).toBe("escalated");
  expect(status("Q-2")).toBe("open");
  expect(within(dock).getByRole("button", { name: "Answer" }).classList.contains("cn-btn")).toBe(true);
});

test("native_controls_inside_a_dock_take_the_field_and_button_look", () => {
  const css = readFileSync(join(__dirname, "../../src/ui/blocks.css"), "utf8");
  expect(css).toMatch(/\.cn-dock select/);
  expect(css).toMatch(/\.cn-dock button:not\(\[class\]\)/);
  expect(css).toMatch(/accent-color: var\(--c-ion\)/);
});

// At the author's request: the dock's header opens it as a full-size tab.
test("team_questions_opens_as_a_tab_from_its_header", async () => {
  const engine = new FakeEngine({
    "session.open": () => ({}),
    "events.subscribe": () => ({}),
    "studio.questions": () => ({ questions: [], next: 1 }),
  });
  const session = await EditorSession.open(new EngineClient(engine));
  const openTab = vi.fn();
  render(<Desk session={session} onOpenTab={openTab} />);
  await act(async () => {
    await new Promise((r) => setTimeout(r, 0));
  });
  const header = screen.getByRole("region", { name: "Team Questions dock" }).querySelector(".cn-dock-header");
  fireEvent.click(within(header as HTMLElement).getByRole("button", { name: "Open Team Questions as a tab" }));
  expect(openTab).toHaveBeenCalledOnce();
});
