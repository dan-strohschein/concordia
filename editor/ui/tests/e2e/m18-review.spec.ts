// M18 review images (run with M18_REVIEW=1): each restyle step's screens, for the author's approval.
import { expect, test } from "./engine";
import { review, reviewing } from "./review";

test.skip(!reviewing, "review images only with M18_REVIEW=1");
test.use({ studio: true, viewport: { width: 1440, height: 900 } });

test("review_18_5_window_frame", async ({ page, engine }) => {
  const { task } = await engine.agent.call<{ task: { id: string } }>("task.create", {
    title: "Ridge boulders",
    role: "level-designer",
    actor: "agent:director#1",
  });
  await engine.agent.call("task.claim", { id: task.id, actor: "agent:level-designer#1" });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await expect(page.getByText("1 agent working")).toBeVisible({ timeout: 15_000 });
  await review(page, "18.5", "editing");
  await page.getByTitle("Play", { exact: true }).click();
  await expect(page.getByRole("status", { name: "Simulation running" })).toBeVisible();
  await review(page, "18.5", "playing");
  await page.getByTitle("Stop", { exact: true }).click();
  await page.getByRole("menuitem", { name: "Editor" }).click();
  await review(page, "18.5", "editor-menu");
});

test("review_18_5b_tab_extras", async ({ page, engine }) => {
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await page.getByRole("button", { name: "Open an editor" }).click();
  await review(page, "18.5b", "plus-menu");
  await page.getByRole("menuitem", { name: /Task board/ }).click();
  await expect(page.getByRole("tab", { name: "Task board", selected: true })).toBeVisible();
  await page.getByRole("menuitem", { name: "Studio" }).click();
  await review(page, "18.5b", "studio-menu");
});

test("review_18_6_left_docks", async ({ page, engine }) => {
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  const tree = page.getByRole("tree", { name: "Scene" });
  await tree.getByText("Pyramid 0.1", { exact: true }).click();
  const ids = await engine.idsByName();
  await engine.agent.call("component.patch", {
    entity: ids["Dropped 1"],
    component: "Transform",
    patch: { translation: [0, 3, 0] },
  });
  await expect(tree.locator("[data-presence]").first()).toBeVisible({ timeout: 15_000 });
  const steel = page.getByRole("treeitem", { name: "brushed_steel.material.ron" });
  await steel.getByText("brushed_steel.material.ron").click();
  await expect(steel.locator("[data-selected='true']")).toBeVisible();
  await expect(page.getByRole("region", { name: "Inspector dock" }).getByText("Loading…")).toBeHidden();
  await page.mouse.move(700, 850);
  await review(page, "18.6", "left-docks");
});

test("review_18_7_viewport", async ({ page, engine }) => {
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await expect(page.getByRole("img", { name: "Viewport" })).toBeVisible({ timeout: 20_000 });
  await page.getByRole("tree", { name: "Scene" }).getByText("Pyramid 0.1", { exact: true }).click();
  await page.getByRole("group", { name: "Tools" }).getByRole("button", { name: "Move" }).click();
  const ids = await engine.idsByName();
  await engine.agent.call("component.patch", {
    entity: ids["Dropped 1"],
    component: "Transform",
    patch: { translation: [0, 3, 0] },
  });
  await expect(page.getByText(/editing$/)).toBeVisible({ timeout: 15_000 });
  const bar = page.getByRole("contentinfo", { name: "Status bar" });
  await expect(bar.getByRole("status", { name: "Render stats" })).toContainText("draws");
  await page.mouse.move(700, 850);
  await review(page, "18.7", "viewport-hud");
  await page.getByRole("button", { name: "View options" }).click();
  await page.getByRole("menu", { name: "Viewport view" }).getByRole("menuitemcheckbox", { name: /Lit/ }).hover();
  await review(page, "18.7", "viewport");
});

test("review_18_8_right_docks", async ({ page, engine }) => {
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await expect(page.getByRole("img", { name: "Viewport" })).toBeVisible({ timeout: 20_000 });
  const { task } = await engine.agent.call<{ task: { id: string } }>("task.create", {
    title: "Ridge boulders",
    role: "level-designer",
    actor: "agent:director#1",
  });
  await engine.agent.call("task.claim", { id: task.id, actor: "agent:level-designer#1" });
  const ask = (text: string) =>
    engine.agent.call<{ question: { id: string } }>("studio.ask", {
      to: "director",
      text,
      task: task.id,
      actor: "agent:level-designer#1",
    });
  await ask("granite or sandstone for the ridge?");
  const { question } = await ask("arena size? 30 or 40 m?");
  await engine.agent.call("studio.escalate", {
    id: question.id,
    reason: "arena scale is a design call",
    actor: "agent:director#1",
  });
  const ids = await engine.idsByName();
  await engine.agent.call("component.patch", {
    entity: ids["Dropped 1"],
    component: "Transform",
    patch: { translation: [0, 3, 0] },
  });
  await page.getByRole("tree", { name: "Scene" }).getByText("Pyramid 0.1", { exact: true }).click();
  await expect(page.getByLabel("Translation x", { exact: true })).toBeVisible();
  await expect(page.getByLabel("1 escalated question").first()).toBeVisible({ timeout: 15_000 });
  await page.mouse.move(700, 850);
  await review(page, "18.8", "right-docks");
  await page.getByRole("button", { name: "Open Team Questions as a tab" }).click();
  await expect(page.getByRole("region", { name: "Team Questions tab" })).toBeVisible();
  await page.mouse.move(700, 850);
  await review(page, "18.8", "questions-tab");
  await page.getByRole("button", { name: "Open Agent Activity as a tab" }).click();
  const activityTab = page.getByRole("region", { name: "Agent Activity tab" });
  await expect(activityTab.getByRole("listitem").filter({ hasText: "agent:test" }).first()).toBeVisible();
  await page.mouse.move(700, 850);
  await review(page, "18.8", "activity-tab");
});

test("review_18_9_bottom_and_tabs", async ({ page, engine }) => {
  const node = (n: number) => `0193b0f2-0000-7000-8000-${n.toString(16).padStart(12, "0")}`;
  await engine.agent.call("graph.apply", {
    path: "graphs/review.graph.ron",
    kind: "Event",
    actor: "agent:test#1",
    edits: [
      { AddNode: { id: node(1), op: "event.on_tick", at: [0, 0] } },
      { AddNode: { id: node(2), op: "math.gt", at: [260, 0] } },
      { AddNode: { id: node(3), op: "branch", at: [520, 0] } },
      { Connect: { from: node(1), from_pin: "dt", to: node(2), to_pin: "a" } },
      { SetValue: { node: node(2), pin: "b", value: { Float: 0.01 } } },
      { Connect: { from: node(2), from_pin: "out", to: node(3), to_pin: "cond" } },
      { ConnectExec: { from: node(1), from_pin: "out", to: node(3), to_pin: "in" } },
    ],
  });
  const create = (title: string, role: string) =>
    engine.agent.call<{ task: { id: string } }>("task.create", { title, role, actor: "agent:director#1" });
  const ridge = await create("Ridge boulders", "level-designer");
  await create("Quarry lighting pass", "tech-artist");
  const review18 = await create("Rockslide graph", "gameplay-programmer");
  await engine.agent.call("task.claim", { id: ridge.task.id, actor: "agent:level-designer#1" });
  await engine.agent.call("task.claim", { id: review18.task.id, actor: "agent:gameplay-programmer#1" });
  await page.goto(`/?engine=${encodeURIComponent(engine.url)}`);
  await expect(page.getByRole("img", { name: "Viewport" })).toBeVisible({ timeout: 20_000 });

  await page.getByRole("tree", { name: "Project files" }).getByText("review.graph.ron", { exact: true }).dblclick();
  await expect(page.getByText("branch", { exact: true })).toBeVisible();
  await page.getByRole("tab", { name: "Output" }).click();
  await page.mouse.move(700, 880);
  await review(page, "18.9", "graph-and-output");

  await page.getByRole("button", { name: "Open an editor" }).click();
  await page.getByRole("menuitem", { name: /Task board/ }).click();
  await expect(page.getByRole("region", { name: "Task board", exact: true })).toBeVisible();
  await page.getByRole("tab", { name: "Studio", exact: true }).click();
  await page.mouse.move(700, 880);
  await review(page, "18.9", "board-and-studio");
});
